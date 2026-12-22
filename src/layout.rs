//! Where the servers go on the map: a graph of the network, laid out by the forces of `fdg-sim`.
//!
//! Every server pushes the others away, and each link is a spring that is longer the slower the
//! link is, so servers that are close in the network are close on the map. The placement is kept
//! while the network stays about the same: the map does not move under the eyes.

use fdg_sim::force::fruchterman_reingold_weighted;
use fdg_sim::glam::Vec3;
use fdg_sim::petgraph::graph::NodeIndex;
use fdg_sim::{ForceGraph, ForceGraphHelper, Simulation, SimulationParameters};

/// A point, or a size, in columns and rows or in the units of the simulation.
pub type Pair = (f64, f64);

/// The placement of the servers, in no particular unit.
#[derive(Clone, Debug, Default)]
pub struct Placement {
    names: Vec<String>,
    links: Vec<(usize, usize)>,
    /// The length of the spring of each link, in the order of `links`.
    lengths: Vec<f32>,
    at: Vec<Pair>,
    /// It changes with the placement.
    pub version: u64,
}

/// Every link between `count` servers, by their positions, the lower first.
pub fn links(count: usize) -> impl Iterator<Item = (usize, usize)> {
    (0..count).flat_map(move |a| (a + 1..count).map(move |b| (a, b)))
}

impl Placement {
    /// Place `names`, with these `links` and the round trips that `latency` tells, in µs.
    pub fn update(
        &mut self,
        names: &[String],
        links: &[(usize, usize)],
        latency: impl Fn(usize, usize) -> Option<f64>,
    ) {
        let trips: Vec<Option<f64>> = links.iter().map(|(a, b)| latency(*a, *b)).collect();
        let least = trips.iter().flatten().copied().fold(f64::MAX, f64::min);
        let lengths: Vec<f32> = trips
            .iter()
            .map(|us| match us {
                Some(us) => 1.0 + 0.25 * (us.max(1.0) / least.max(1.0)).log10().min(4.0),
                None => 1.25,
            } as f32)
            .collect();
        let near = |(a, b): (&f32, &f32)| (a - b).abs() < 0.2;
        let same = self.names == names && self.links == links;
        if same && self.lengths.iter().zip(&lengths).all(near) {
            return;
        }
        self.at = self.simulate(names, links, &lengths);
        self.links = links.to_vec();
        self.names = names.to_vec();
        self.lengths = lengths;
        self.version += 1;
    }

    /// Let the forces settle, from where the servers are or, for the new ones, from a circle.
    fn simulate(&self, names: &[String], links: &[(usize, usize)], lengths: &[f32]) -> Vec<Pair> {
        const SCALE: f32 = 45.0;
        let mut graph: ForceGraph<(), f32> = ForceGraph::default();
        let nodes: Vec<NodeIndex> = names
            .iter()
            .map(|name| graph.add_force_node(name, ()))
            .collect();
        for (&(a, b), length) in links.iter().zip(lengths) {
            // the spring and the push between two servers balance at SCALE * length; the springs of
            // one with few links hold it alone against the push of all the others
            let of = |node| {
                links
                    .iter()
                    .filter(|(a, b)| *a == node || *b == node)
                    .count()
            };
            let alone = (names.len() - 1) as f32 / of(a).min(of(b)) as f32;
            graph.add_edge(nodes[a], nodes[b], length.powi(-3) * alone);
        }
        let force = fruchterman_reingold_weighted(SCALE, 0.9);
        let mut simulation = Simulation::from_graph(graph, SimulationParameters::from_force(force));
        for (index, node) in nodes.iter().enumerate() {
            let known = self.names.iter().position(|name| *name == names[index]);
            let place = known.map(|known| self.at[known]).unwrap_or_else(|| {
                let angle = std::f64::consts::TAU * index as f64 / names.len() as f64;
                // not quite a circle, where the forces could balance by mistake
                let radius = SCALE as f64 * (1.0 + 0.07 * (index % 3) as f64);
                (radius * angle.cos(), radius * angle.sin())
            });
            // the crate puts the servers at random: the same network must give the same map
            let place = Vec3::new(place.0 as f32, place.1 as f32, 0.0);
            let node = &mut simulation.get_graph_mut()[*node];
            (node.location, node.old_location) = (place, place);
        }
        for _ in 0..(20_000 / names.len().max(1)).clamp(100, 1500) {
            simulation.update(0.035);
        }
        let graph = simulation.get_graph();
        let settled: Vec<Pair> = nodes
            .iter()
            .map(|node| graph[*node].location)
            .map(|at| (at.x as f64, at.y as f64))
            .collect();
        if settled
            .iter()
            .all(|at| at.0.is_finite() && at.1.is_finite())
        {
            settled
        } else {
            vec![(0.0, 0.0); names.len()]
        }
    }

    /// The centres of the servers in an area of `size`, after a turn of `angle`, with `margin` left
    /// free on each side. The map takes all the room there is, in both directions.
    pub fn fit(&self, angle: f64, size: Pair, margin: Pair) -> Vec<Pair> {
        let (sin, cos) = angle.sin_cos();
        let turned: Vec<Pair> = self
            .at
            .iter()
            .map(|(x, y)| (x * cos - y * sin, x * sin + y * cos))
            .collect();
        let range = |of: fn(&Pair) -> f64| {
            let values = turned.iter().map(of);
            let low = values.clone().fold(f64::MAX, f64::min);
            (low, values.fold(f64::MIN, f64::max) - low)
        };
        let ((left, wide), (top, tall)) = (range(|p| p.0), range(|p| p.1));
        let largest = wide.max(tall).max(1e-9);
        let spread = |value: f64, low: f64, extent: f64, size: f64, margin: f64| {
            let room = (size - 2.0 * margin).max(0.0);
            if extent < largest * 0.03 {
                size / 2.0 // they are in a row
            } else {
                margin + (value - low) / extent * room
            }
        };
        turned
            .iter()
            .map(|(x, y)| {
                (
                    spread(*x, left, wide, size.0, margin.0),
                    spread(*y, top, tall, size.1, margin.1),
                )
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(count: usize) -> Vec<String> {
        (0..count).map(|i| format!("n{i}")).collect()
    }

    fn mesh(count: usize) -> Vec<(usize, usize)> {
        links(count).collect()
    }

    fn distance(a: Pair, b: Pair) -> f64 {
        (a.0 - b.0).hypot(a.1 - b.1)
    }

    #[test]
    fn servers_that_are_close_in_the_network_are_close_on_the_map() {
        let mut placement = Placement::default();
        // the last one is far from the others
        placement.update(&names(4), &mesh(4), |_, b| {
            Some(if b == 3 { 40_000.0 } else { 200.0 })
        });
        let at = &placement.at;
        for (a, b) in [(0, 1), (0, 2), (1, 2)] {
            for near in [a, b] {
                assert!(distance(at[a], at[b]) < distance(at[near], at[3]), "{at:?}");
            }
        }
    }

    #[test]
    fn a_server_with_one_link_stays_near() {
        for count in [2, 5, 9, 30] {
            let mut links = mesh(count);
            links.push((0, count)); // linked to the first one only
            let mut placement = Placement::default();
            placement.update(&names(count + 1), &links, |_, _| None);
            let at = &placement.at;
            let between = links[..links.len() - 1].iter();
            let far = between.map(|(a, b)| distance(at[*a], at[*b]));
            let far = far.fold(0.0, f64::max);
            assert!(distance(at[0], at[count]) < far * 1.6, "{count}: {at:?}");
        }
    }

    #[test]
    fn the_map_moves_only_when_the_network_changes() {
        let mut placement = Placement::default();
        placement.update(&names(5), &mesh(5), |a, b| Some(200.0 + (a * b) as f64));
        let before = placement.at.clone();
        placement.update(&names(5), &mesh(5), |a, b| Some(230.0 - (a * b) as f64));
        assert_eq!((placement.version, &placement.at), (1, &before));
        placement.update(&names(6), &mesh(6), |_, _| Some(200.0));
        assert_eq!((placement.version, placement.at.len()), (2, 6));
        // and the same network gives the same map
        let mut other = Placement::default();
        other.update(&names(5), &mesh(5), |a, b| Some(200.0 + (a * b) as f64));
        assert_eq!(other.at, before);
    }

    #[test]
    fn the_servers_stay_inside_the_area_and_apart() {
        for count in [1, 2, 3, 4, 7, 12, 40] {
            let mut placement = Placement::default();
            placement.update(&names(count), &mesh(count), |_, _| None);
            let at = placement.fit(0.3, (100.0, 40.0), (10.0, 2.0));
            assert_eq!(at.len(), count);
            for (x, y) in &at {
                assert!(
                    (9.99..=90.01).contains(x) && (1.99..=38.01).contains(y),
                    "{at:?}"
                );
            }
            for (a, b) in links(count) {
                assert!(distance(at[a], at[b]) > 1.0, "{count}: {at:?}");
            }
        }
        assert!(
            Placement::default()
                .fit(0.0, (10.0, 10.0), (1.0, 1.0))
                .is_empty()
        );
    }
}
