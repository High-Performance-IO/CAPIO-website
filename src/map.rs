//! The map of the network: the servers as boxes, on each link its round trip and bandwidth, and this
//! monitor beside the servers that it talks to.

use std::f64::consts::PI;

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};
use ratatui::symbols::Marker;
use ratatui::text::{Line, Span};
use ratatui::widgets::canvas::{Canvas, Line as Stroke};
use ratatui::widgets::{Block, BorderType, Clear, Paragraph};

use crate::app::App;
use crate::format::{self, Clip, clip};
use crate::layout::{Pair, Placement, links};
use crate::theme::{
    ACCENT, BAD, BG, BORDER, BRIGHT, FAINT, GOOD, MUTED, RAISED, SELECTED, SELECTED_IDLE, TEXT,
    WARN, base, bold, fg, latency,
};
use crate::ui::{span, spinner, strong};
use crate::views;

/// The name of this monitor in the graph, that no server has.
const MONITOR: &str = "\0monitor";

/// How much each server shows, from the most.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Detail {
    /// A box, with its name, its apps and the blocked ones.
    #[default]
    Box,
    /// Its name alone.
    Name,
    /// A dot.
    Dot,
}

/// What the map keeps from a drawing to the next.
#[derive(Clone, Debug, Default)]
pub struct MapState {
    placement: Placement,
    /// The size and the version of the placement that the two after are for.
    fitted: Option<(u16, u16, u64)>,
    angle: f64,
    detail: Detail,
}

/// What a drawing tells: where the servers and the links are, for the mouse, and how many links
/// had no room for their numbers.
#[derive(Clone, Debug, Default)]
pub struct Drawn {
    pub servers: Vec<(Rect, String)>,
    pub links: Vec<(Rect, (String, String))>,
    pub without_numbers: usize,
    /// There are too many links for the numbers of all: only those of the lit servers show.
    pub crowded: bool,
}

/// A rectangle in columns and rows: left, top, right, bottom.
#[derive(Clone, Copy, Debug)]
struct Patch(f64, f64, f64, f64);

impl Patch {
    fn around(center: Pair, size: Pair) -> Patch {
        // on whole cells, as it is drawn
        let left = (center.0 - size.0 / 2.0).round();
        let top = (center.1 - size.1 / 2.0).round();
        Patch(left, top, left + size.0, top + size.1)
    }

    fn overlaps(&self, other: &Patch) -> bool {
        self.0 < other.2 && other.0 < self.2 && self.1 < other.3 && other.1 < self.3
    }

    /// Moved by as little as it takes to be in an area of `size`, if it fits.
    fn moved_inside(self, size: Pair) -> Patch {
        let x = (size.0 - self.2).min(0.0).max(-self.0);
        let y = (size.1 - self.3).min(0.0).max(-self.1);
        Patch(self.0 + x, self.1 + y, self.2 + x, self.3 + y)
    }

    fn is_inside(&self, size: Pair) -> bool {
        self.0 >= 0.0 && self.1 >= 0.0 && self.2 <= size.0 && self.3 <= size.1
    }

    /// Whether the segment from `a` to `b` goes through it.
    fn is_crossed(&self, a: Pair, b: Pair) -> bool {
        let (mut from, mut to) = (0.0f64, 1.0f64);
        for (start, delta, low, high) in [
            (a.0, b.0 - a.0, self.0, self.2),
            (a.1, b.1 - a.1, self.1, self.3),
        ] {
            if delta.abs() < 1e-9 {
                if start <= low || start >= high {
                    return false;
                }
                continue;
            }
            let (one, two) = ((low - start) / delta, (high - start) / delta);
            from = from.max(one.min(two));
            to = to.min(one.max(two));
        }
        from < to
    }

    fn area(&self, inside: Rect) -> Rect {
        Rect::new(
            inside.x + self.0.max(0.0) as u16,
            inside.y + self.1.max(0.0) as u16,
            (self.2 - self.0) as u16,
            (self.3 - self.1) as u16,
        )
        .intersection(inside)
    }
}

/// Find room for a label of one of `sizes`, the first that has it, on the link from `a` to `b`:
/// off `taken`, near the middle, and over as few of the other `lines` as possible.
fn find_room(
    (a, b): (Pair, Pair),
    sizes: &[Pair],
    taken: &[Patch],
    lines: &[(Pair, Pair)],
    area: Pair,
) -> Option<(usize, Patch)> {
    sizes.iter().enumerate().find_map(|(index, size)| {
        (0..=16)
            .map(|step| {
                0.5 + 0.02 * f64::from((step + 1) / 2 * if step % 2 == 0 { 1 } else { -1 }) * 2.0
            })
            .map(|t| {
                let center = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
                (t, Patch::around(center, *size))
            })
            .filter(|(_, patch)| {
                patch.is_inside(area) && !taken.iter().any(|other| other.overlaps(patch))
            })
            .map(|(t, patch)| {
                let crossed = lines
                    .iter()
                    .filter(|(c, d)| patch.is_crossed(*c, *d))
                    .count();
                (crossed as f64 + (t - 0.5).abs() * 4.0, patch)
            })
            .min_by(|one, two| one.0.total_cmp(&two.0))
            .map(|(_, patch)| (index, patch))
    })
}

/// A link of the graph, by the positions of its ends, and the size of its text.
#[derive(Clone, Copy, Debug)]
struct Edge {
    a: usize,
    b: usize,
    text: Pair,
}

/// The ways to write the entry point `via` of the monitor, from the most complete one.
fn entry_point(via: &str) -> Vec<Vec<Line<'static>>> {
    let (kind, address) = match via.split_once(':') {
        Some(("unix", path)) => ("unix socket", path),
        Some(("tcp", address)) => ("tcp", address),
        _ => ("entry point", via),
    };
    let name = address.rsplit('/').next().unwrap_or(address);
    let line = |text: &str| clip(&Line::from(span(text, TEXT)), 40, Clip::Start);
    let kind = Line::from(strong(kind, ACCENT));
    vec![
        vec![kind.clone(), line(address)],
        vec![kind.clone(), line(name)],
        vec![line(name)],
        vec![kind],
    ]
}

/// The size of a text on a link, with a column free on each side.
fn size_of_text(lines: &[Line]) -> Pair {
    let width = lines.iter().map(Line::width).max().unwrap_or(0);
    (width as f64 + 2.0, lines.len() as f64)
}

impl MapState {
    /// The centres of the servers, whose boxes have the size that `size_of` tells, in `area`.
    fn arrange(
        &mut self,
        area: Rect,
        edges: &[Edge],
        size_of: impl Fn(Detail) -> Pair,
    ) -> Vec<Pair> {
        const TURNS: usize = 24;
        let size = (f64::from(area.width), f64::from(area.height));
        let fit = |state: &MapState, detail, angle| {
            let (width, height) = size_of(detail);
            state
                .placement
                .fit(angle, size, (width / 2.0, height / 2.0))
        };
        let key = (area.width, area.height, self.placement.version);
        if self.fitted != Some(key) {
            // turn the map to where the most links have room for their numbers
            let mut best = (f64::MIN, 0.0, Detail::Dot);
            // a box is worth less than the numbers of a link; without the names a map says little
            for (detail, worth) in [
                (Detail::Box, 1009.0),
                (Detail::Name, 1000.0),
                (Detail::Dot, 0.0),
            ] {
                for turn in 0..TURNS {
                    let angle = PI * turn as f64 / TURNS as f64;
                    let score =
                        Self::score(&fit(self, detail, angle), size_of(detail), edges, size);
                    if let Some(score) = score.map(|score| score + worth)
                        && score > best.0 + 1e-6
                    {
                        best = (score, angle, detail);
                    }
                }
            }
            (self.angle, self.detail) = (best.1, best.2);
            self.fitted = Some(key);
        }
        fit(self, self.detail, self.angle)
    }

    /// How good a map is, none if two servers overlap: the links that have room for their numbers
    /// first, then the space around each server.
    fn score(at: &[Pair], server: Pair, edges: &[Edge], area: Pair) -> Option<f64> {
        let mut taken: Vec<Patch> = at.iter().map(|at| Patch::around(*at, server)).collect();
        let pairs: Vec<(usize, usize)> = links(at.len()).collect();
        if server.0 > 1.0 && pairs.iter().any(|(a, b)| taken[*a].overlaps(&taken[*b])) {
            return None;
        }
        let through = edges.iter().filter(|Edge { a, b, .. }| {
            let others = taken.iter().enumerate().filter(|(i, _)| i != a && i != b);
            others
                .into_iter()
                .any(|(_, patch)| patch.is_crossed(at[*a], at[*b]))
        });
        let through = through.count() as f64;
        let apart = pairs
            .iter()
            .map(|(a, b)| ((at[*a].0 - at[*b].0) / 2.0).hypot(at[*a].1 - at[*b].1))
            .fold(area.0, f64::min);
        let mut placed = 0;
        if edges.len() <= 70 {
            for Edge { a, b, text } in edges {
                if let Some((_, patch)) = find_room((at[*a], at[*b]), &[*text], &taken, &[], area) {
                    taken.push(patch);
                    placed += 1;
                }
            }
        }
        Some(f64::from(placed) * 10.0 - through * 15.0 + apart / area.0.max(1.0))
    }
}

/// The numbers of the link between `a` and `b`, from the most complete form to the shortest.
fn numbers(app: &App, a: &str, b: &str) -> Vec<Vec<Line<'static>>> {
    let is_this =
        |link: &(String, String)| (link.0 == a && link.1 == b) || (link.0 == b && link.1 == a);
    let measured = app.measuring.as_ref().and_then(|m| m.link.as_ref());
    if measured.is_some_and(is_this) {
        let text = vec![strong(spinner(), ACCENT), span("measuring", ACCENT)];
        return vec![
            vec![Line::from(text)],
            vec![Line::from(strong(spinner(), ACCENT))],
        ];
    }
    let records = [(a, b), (b, a)].map(|(from, to)| {
        app.links
            .get(&(from.to_string(), to.to_string()))
            .map(|record| &record.link)
    });
    let Some(us) = views::round_trip(app, a, b) else {
        if records.iter().flatten().any(|link| link.error.is_some()) {
            return vec![vec![Line::from(strong("failed", BAD))]];
        }
        return Vec::new();
    };
    let trip = strong(format::latency(us), latency(us));
    let rates: Vec<f64> = records
        .iter()
        .flatten()
        .filter_map(|link| link.probe.as_ref())
        .map(|probe| probe.mbit_s)
        .collect();
    if rates.is_empty() {
        return vec![vec![Line::from(trip)]];
    }
    let rate = span(format::rates(&rates), TEXT);
    vec![
        vec![Line::from(trip.clone()), Line::from(rate.clone())],
        vec![Line::from(vec![trip.clone(), Span::raw("  "), rate])],
        vec![Line::from(trip)],
    ]
}

/// How a link is drawn.
struct Wire {
    ends: (Pair, Pair),
    color: Color,
    /// Through a relay of the tailnet.
    dashed: bool,
    /// The link that is selected.
    thick: bool,
}

impl Wire {
    fn strokes(&self) -> Vec<(Pair, Pair)> {
        let (a, b) = self.ends;
        let along = |t: f64| (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
        let mut strokes = Vec::new();
        if self.dashed {
            // a row is about twice as tall as a column is wide
            let length = (b.0 - a.0).hypot((b.1 - a.1) * 2.0);
            let dashes = (length / 4.0).ceil().max(1.0) as usize;
            for dash in 0..dashes {
                let start = dash as f64 / dashes as f64;
                strokes.push((along(start), along(start + 0.55 / dashes as f64)));
            }
        } else {
            strokes.push((a, b));
        }
        if self.thick {
            // beside it, by a dot of the Braille cells
            let flat = (b.0 - a.0).abs() > (b.1 - a.1).abs() * 2.0;
            let (x, y) = if flat { (0.0, 0.25) } else { (0.5, 0.0) };
            let beside = |(p, q): &(Pair, Pair)| ((p.0 + x, p.1 + y), (q.0 + x, q.1 + y));
            strokes.extend(strokes.iter().map(beside).collect::<Vec<_>>());
        }
        strokes
    }
}

/// Draw the map of `servers` in `area`. The box of `server` and the link `link` are lit.
pub fn draw(
    frame: &mut Frame,
    app: &mut App,
    area: Rect,
    server: Option<&str>,
    link: Option<&(String, String)>,
) -> Drawn {
    let mut state = std::mem::take(&mut app.map);
    let drawn = draw_with(frame, app, &mut state, area, server, link);
    app.map = state;
    drawn
}

fn draw_with(
    frame: &mut Frame,
    app: &App,
    state: &mut MapState,
    area: Rect,
    server: Option<&str>,
    link: Option<&(String, String)>,
) -> Drawn {
    let mut drawn = Drawn::default();
    let servers = &app.snapshot.servers;
    let mut names: Vec<String> = servers.iter().map(|server| server.node.clone()).collect();
    if names.is_empty() || area.width < 8 || area.height < 3 {
        return drawn;
    }
    let count = names.len();
    // this monitor is in the graph too, linked to the servers it is connected to
    let entries: Vec<usize> = (0..count).filter(|index| servers[*index].direct).collect();
    let mut pairs: Vec<(usize, usize)> = links(count).collect();
    if !entries.is_empty() {
        names.push(MONITOR.into());
        pairs.extend(entries.iter().map(|entry| (*entry, count)));
    }
    let trip = |a: usize, b: usize| views::round_trip(app, &names[a], &names[b]);
    state.placement.update(&names, &pairs, trip);

    // the boxes are all as wide as the longest name needs, within reason
    let longest = names.iter().map(|name| Span::raw(name).width()).max();
    let widest = (area.width / 3).clamp(8, 28);
    let name_width = (longest.unwrap_or(0) as u16 + 4).clamp(18, widest.max(18));
    let size_of = |detail| match detail {
        Detail::Box => (f64::from(name_width), 3.0),
        Detail::Name => (f64::from(name_width), 1.0),
        Detail::Dot => (1.0, 1.0),
    };
    let edges: Vec<Edge> = pairs
        .iter()
        .rev() // the entry points choose first, as when they are drawn
        .map(|&(a, b)| {
            let text = match b == count {
                true => size_of_text(&entry_point(&servers[a].via)[1]),
                false => (14.0, 2.0),
            };
            Edge { a, b, text }
        })
        .collect();
    let at = state.arrange(area, &edges, size_of);
    let size = (f64::from(area.width), f64::from(area.height));

    drawn.crowded = (count * (count - 1) / 2) as f64 * 90.0 > size.0 * size.1;
    let is_lit = |a: usize, b: usize| {
        link.is_some_and(|(from, to)| {
            (names[a] == *from && names[b] == *to) || (names[a] == *to && names[b] == *from)
        })
    };
    let is_end = |name: &String| {
        server.is_some_and(|server| name == server)
            || link.is_some_and(|(from, to)| name == from || name == to)
    };
    let touches = |a: usize, b: usize| b == count || is_end(&names[a]) || is_end(&names[b]);
    // the ones that matter now first: they choose their room, and are drawn over the others
    pairs.sort_by_key(|&(a, b)| (b != count, !is_lit(a, b), !touches(a, b)));
    let wires: Vec<Wire> = pairs
        .iter()
        .map(|&(a, b)| Wire {
            ends: (at[a], at[b]),
            color: match trip(a, b) {
                _ if b == count => ACCENT,
                Some(_) if drawn.crowded && !touches(a, b) => RAISED,
                Some(us) => latency(us),
                None => SELECTED_IDLE,
            },
            dashed: views::tailnet_link(app, &names[a], &names[b])
                .is_some_and(|link| link.direct.is_empty()),
            thick: is_lit(a, b),
        })
        .collect();
    // half a cell: the centre of the cell that a server is on
    let point = |(x, y): Pair| (x, size.1 - y);
    let canvas = Canvas::default()
        .background_color(BG)
        .marker(Marker::Braille)
        .x_bounds([0.0, size.0])
        .y_bounds([0.0, size.1])
        .paint(|context| {
            for wire in wires.iter().rev() {
                for (from, to) in wire.strokes() {
                    let ((x1, y1), (x2, y2)) = (point(from), point(to));
                    context.draw(&Stroke::new(x1, y1, x2, y2, wire.color));
                }
                context.layer();
            }
        });
    frame.render_widget(canvas, area);

    // where only dots fit, the lit servers still have their names
    let detail_of = |name: &String| match state.detail {
        Detail::Dot if is_end(name) || name == MONITOR => Detail::Name,
        detail => detail,
    };
    let boxes: Vec<Patch> = at
        .iter()
        .zip(&names)
        .map(|(at, name)| Patch::around(*at, size_of(detail_of(name))).moved_inside(size))
        .collect();
    let mut taken = boxes.clone();
    for (index, &(a, b)) in pairs.iter().enumerate() {
        if drawn.crowded && !touches(a, b) {
            break; // the ones that touch come first
        }
        let forms = match b == count {
            true => entry_point(&servers[a].via),
            false => numbers(app, &names[a], &names[b]),
        };
        if forms.is_empty() {
            continue;
        }
        let sizes: Vec<Pair> = forms.iter().map(|lines| size_of_text(lines)).collect();
        let others: Vec<(Pair, Pair)> = wires
            .iter()
            .enumerate()
            .filter(|(other, _)| *other != index)
            .map(|(_, wire)| wire.ends)
            .collect();
        let Some((form, patch)) = find_room(wires[index].ends, &sizes, &taken, &others, size)
        else {
            drawn.without_numbers += usize::from(b != count);
            continue;
        };
        // the last form of several leaves something out
        drawn.without_numbers +=
            usize::from(b != count && forms.len() > 1 && form + 1 == forms.len());
        taken.push(patch);
        let place = patch.area(area);
        let background = if is_lit(a, b) { SELECTED } else { BG };
        let text = Paragraph::new(forms[form].clone())
            .style(Style::new().bg(background))
            .centered();
        frame.render_widget(Clear, place);
        frame.render_widget(text, place);
        if b != count {
            drawn
                .links
                .push((place, (names[a].clone(), names[b].clone())));
        }
    }
    let mut order: Vec<usize> = (0..names.len()).collect();
    order.sort_by_key(|index| is_end(&names[*index])); // the lit ones over the others
    for index in order {
        let name = &names[index];
        let place = boxes[index].area(area);
        if index == count {
            draw_monitor(frame, detail_of(name), place);
            continue;
        }
        draw_server(frame, app, index, detail_of(name), is_end(name), place);
        drawn.servers.push((place, name.clone()));
    }
    drawn
}

/// This monitor, which is not a server.
fn draw_monitor(frame: &mut Frame, detail: Detail, place: Rect) {
    let name = strong("capio-monitor", ACCENT);
    frame.render_widget(Clear, place);
    if detail != Detail::Box {
        let line = Line::from(vec![span(" ◆ ", ACCENT), name]);
        frame.render_widget(Paragraph::new(line).style(base()), place);
        return;
    }
    let block = Block::bordered()
        .border_type(BorderType::Double)
        .border_style(fg(ACCENT))
        .style(base())
        .title(Line::from(vec![Span::raw(" "), name, Span::raw(" ")]));
    let inner = block.inner(place);
    frame.render_widget(block, place);
    let line = Line::from(vec![span(" ◆ ", ACCENT), span("you are here", TEXT)]);
    frame.render_widget(line, inner);
}

fn draw_server(frame: &mut Frame, app: &App, index: usize, detail: Detail, lit: bool, place: Rect) {
    let server = &app.snapshot.servers[index];
    let color = match &server.info {
        Some(_) => GOOD,
        None if server.control_is_off() => WARN,
        None => BAD,
    };
    frame.render_widget(Clear, place);
    if detail == Detail::Dot {
        let color = if lit { ACCENT } else { color };
        frame.render_widget(strong("●", color), place);
        return;
    }
    let width = place.width as usize;
    let name = |room: usize| {
        let line = Line::from(Span::styled(server.node.clone(), bold(BRIGHT)));
        clip(&line, room, Clip::End)
    };
    let background = if lit { SELECTED } else { BG };
    if detail == Detail::Name {
        let mut line = Line::from(vec![span(" ● ", color)]);
        line.extend(name(width.saturating_sub(4)));
        frame.render_widget(Paragraph::new(line).style(base().bg(background)), place);
        return;
    }
    let mut title = Line::from(" ");
    title.extend(name(width.saturating_sub(4)));
    title.push_span(" ");
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(fg(if lit { ACCENT } else { BORDER }))
        .style(base().bg(background))
        .title(title);
    let blocked = app
        .waiters()
        .filter(|(node, _)| *node == server.node)
        .count();
    let mut line = Line::from(vec![span(" ● ", color)]);
    match &server.info {
        Some(_) => {
            line.push_span(span(format::count(server.clients.len(), "app"), TEXT));
            if blocked > 0 {
                line.push_span(span(format!(" ◷ {blocked}"), WARN));
            }
        }
        None if server.control_is_off() => line.push_span(span("control off", MUTED)),
        None => line.push_span(span("no answer", MUTED)),
    }
    let inner = block.inner(place);
    frame.render_widget(block, place);
    frame.render_widget(clip(&line, inner.width as usize, Clip::End), inner);
}

/// What the lines of the map mean, for its border.
pub fn legend(app: &App) -> Line<'static> {
    let nodes = app.live_nodes();
    let tailnet =
        links(nodes.len()).any(|(a, b)| views::tailnet_link(app, &nodes[a], &nodes[b]).is_some());
    let mut spans = Vec::new();
    if tailnet {
        spans.extend([
            span(" ── ", TEXT),
            span("direct  ", MUTED),
            span("╌╌ ", TEXT),
            span("relayed ", MUTED),
        ]);
    }
    let speeds = app.links.values().any(|record| record.link.probe.is_some());
    if nodes.len() > 1 && !speeds && app.measuring.is_none() {
        spans.extend([strong(" m ", ACCENT), span("measures the speeds ", MUTED)]);
    }
    if spans.is_empty() {
        spans.push(span("", FAINT));
    }
    Line::from(spans)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_label_goes_where_nothing_is() {
        let ends = ((0.0, 10.0), (100.0, 10.0));
        let area = (100.0, 20.0);
        let middle = Patch::around((50.0, 10.0), (10.0, 2.0));
        let (_, first) = find_room(ends, &[(10.0, 2.0)], &[], &[], area).unwrap();
        assert!(first.overlaps(&middle));
        let (_, second) = find_room(ends, &[(10.0, 2.0)], &[first], &[], area).unwrap();
        assert!(!second.overlaps(&first));
        // no room for the first size: the second one is taken
        let all = Patch(0.0, 0.0, 100.0, 9.0);
        let (form, _) = find_room(ends, &[(10.0, 4.0), (10.0, 1.0)], &[all], &[], area).unwrap();
        assert_eq!(form, 1);
        let full = Patch(0.0, 0.0, 100.0, 20.0);
        assert!(find_room(ends, &[(10.0, 1.0)], &[full], &[], area).is_none());
        // it leaves the line of another link free
        let crossing = ((50.0, 0.0), (50.0, 20.0));
        let (_, aside) = find_room(ends, &[(10.0, 2.0)], &[], &[crossing], area).unwrap();
        assert!(!aside.is_crossed(crossing.0, crossing.1));
    }

    #[test]
    fn an_entry_point_is_written_in_the_room_there_is() {
        let text = |via: &str| -> Vec<Vec<String>> {
            let forms = entry_point(via);
            let lines = |form: &Vec<Line>| form.iter().map(Line::to_string).collect();
            forms.iter().map(lines).collect()
        };
        let unix = text("unix:/tmp/capio_control_x.sock");
        assert_eq!(unix[0], ["unix socket", "/tmp/capio_control_x.sock"]);
        assert_eq!(unix[2], ["capio_control_x.sock"]);
        assert_eq!(text("tcp:node:7602")[0], ["tcp", "node:7602"]);
        assert_eq!(size_of_text(&entry_point("tcp:node:7602")[0]), (11.0, 2.0));
    }

    #[test]
    fn a_line_crosses_a_patch_or_not() {
        let patch = Patch(10.0, 10.0, 20.0, 12.0);
        assert!(patch.is_crossed((0.0, 0.0), (30.0, 22.0)));
        assert!(!patch.is_crossed((0.0, 0.0), (30.0, 0.0)));
        assert!(!patch.is_crossed((0.0, 0.0), (5.0, 5.0))); // it ends before
        assert!(patch.is_crossed((15.0, 0.0), (15.0, 30.0)));
        assert!(!patch.is_crossed((25.0, 0.0), (25.0, 30.0)));
    }
}
