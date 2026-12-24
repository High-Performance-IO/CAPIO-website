//! The traffic of the servers in the tailnet: one line for each server, and one for each connection
//! of the server that is picked. It is drawn from the byte counters that the servers report.

use std::collections::{BTreeMap, HashMap};

use eframe::egui::{self, RichText, Ui};
use serde_json::Value;

use super::charts::{self, Chart, Dash, Series};
use super::fmt::{self, Json, bytes, clean, natural, quiet};
use super::network::tailnet_path;
use super::{Act, App, Look};

/// As many as the dashboard keeps.
const POINTS: usize = 450;
const DASHES: [Dash; 3] = [Dash::Solid, Dash::Dashed, Dash::Dotted];

/// Received and sent per second, at a time.
type Point = (i64, f64, f64);

#[derive(Default)]
pub struct Traffic {
    /// By server, then by the machine at the other end.
    data: BTreeMap<String, BTreeMap<String, Vec<Point>>>,
    /// The server whose connections show; none for all the servers.
    pub of: String,
    /// The slot of colour of each line, for each chart: a line keeps its own while others come and go.
    slots: HashMap<String, HashMap<String, usize>>,
}

fn speed(value: f64) -> String {
    format!("{}/s", bytes(value))
}

impl Traffic {
    /// The traffic since the dashboard started.
    pub fn load(&mut self, all: &Value) {
        self.data.clear();
        for (node, machines) in all.as_object().into_iter().flatten() {
            for (host, points) in machines.as_object().into_iter().flatten() {
                let points = points
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|p| Some((p[0].as_i64()?, p[1].as_f64()?, p[2].as_f64()?)));
                self.data
                    .entry(node.clone())
                    .or_default()
                    .insert(host.clone(), points.collect());
            }
        }
    }

    /// Add the last rates of `servers`.
    pub fn record(&mut self, servers: &Value) {
        for s in servers.as_array().into_iter().flatten() {
            let answered = s.i("answered_ms");
            for t in s.list("tailnet") {
                let (received, sent) = (
                    t.f("received_per_second").round(),
                    t.f("sent_per_second").round(),
                );
                let machines = self.data.entry(s.s("node").to_string()).or_default();
                if !machines.contains_key(t.s("host")) && received == 0.0 && sent == 0.0 {
                    continue; // most machines of a tailnet never talk
                }
                let points = machines.entry(t.s("host").to_string()).or_default();
                if points.last().is_some_and(|p| p.0 >= answered) {
                    continue;
                }
                points.push((answered, received, sent));
                if points.len() > POINTS {
                    points.remove(0);
                }
            }
        }
    }
}

/// The sum of the connections of a server at each time: it reads them all at once.
fn sum<'a>(connections: impl Iterator<Item = &'a Vec<Point>>) -> Vec<Point> {
    let mut total: BTreeMap<i64, (f64, f64)> = BTreeMap::new();
    for points in connections {
        for (ms, received, sent) in points {
            let it = total.entry(*ms).or_default();
            it.0 += received;
            it.1 += sent;
        }
    }
    total.into_iter().map(|(ms, (r, s))| (ms, r, s)).collect()
}

struct Dressed {
    name: String,
    host: String,
    points: Vec<Point>,
    color: egui::Color32,
    dash: Dash,
}

/// A colour and a dash for each line, the busiest if there are too many.
fn dress(
    slots: &mut HashMap<String, usize>,
    dark: bool,
    mut lines: Vec<(String, String, Vec<Point>)>,
) -> Vec<Dressed> {
    let most = fmt::SERIES.len() * DASHES.len();
    let total = |points: &[Point]| points.iter().map(|p| p.1 + p.2).sum::<f64>();
    if lines.len() > most {
        lines.sort_by(|a, b| total(&b.2).total_cmp(&total(&a.2)));
        lines.truncate(most);
    }
    slots.retain(|name, _| lines.iter().any(|l| &l.0 == name));
    let mut names: Vec<&String> = lines.iter().map(|l| &l.0).collect();
    names.sort();
    for name in names {
        if !slots.contains_key(name) {
            let free = (0..most)
                .find(|i| !slots.values().any(|v| v == i))
                .unwrap_or(0);
            slots.insert(name.clone(), free);
        }
    }
    let mut dressed: Vec<Dressed> = lines
        .into_iter()
        .map(|(name, host, points)| {
            let slot = slots[&name];
            Dressed {
                color: fmt::series(dark, fmt::SERIES[slot % fmt::SERIES.len()]),
                dash: DASHES[slot / fmt::SERIES.len()],
                name,
                host,
                points,
            }
        })
        .collect();
    dressed.sort_by(|a, b| natural(&a.name, &b.name));
    dressed
}

pub fn has_traffic(look: &Look) -> bool {
    look.list("servers")
        .iter()
        .any(|s| !s.list("tailnet").is_empty())
}

pub fn panel(app: &mut App, ui: &mut Ui, look: &Look, id: &str) {
    let mut servers: Vec<&Value> = look
        .list("servers")
        .iter()
        .filter(|s| s.has("info") && !s.list("tailnet").is_empty())
        .collect();
    servers.sort_by(|a, b| natural(a.s("node"), b.s("node")));
    let picked = servers
        .iter()
        .find(|s| s.s("node") == app.traffic.of)
        .copied();
    fmt::panel_with(
        ui,
        "Server traffic",
        app,
        |ui, app| {
            let mut of = app.traffic.of.clone();
            let shown = if picked.is_some() {
                of.clone()
            } else {
                "All servers".to_string()
            };
            egui::ComboBox::from_id_salt(("traffic", id))
                .selected_text(shown)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut of, String::new(), "All servers");
                    for s in &servers {
                        ui.selectable_value(&mut of, s.s("node").to_string(), s.s("node"));
                    }
                });
            if of != app.traffic.of {
                app.acts.push(Act::Traffic(of));
            }
        },
        |ui, app| match picked {
            Some(server) => split(app, ui, id, server),
            None => together(app, ui, id, &servers),
        },
    );
}

/// One line for each server: all that it receives and sends.
fn together(app: &mut App, ui: &mut Ui, id: &str, servers: &[&Value]) {
    let dark = ui.visuals().dark_mode;
    let lines = servers
        .iter()
        .map(|s| {
            let node = s.s("node").to_string();
            let points = app
                .traffic
                .data
                .get(&node)
                .map(|m| sum(m.values()))
                .unwrap_or_default();
            (node.clone(), node, points)
        })
        .collect();
    let slots = app.traffic.slots.entry(String::new()).or_default();
    let lines = dress(slots, dark, lines);
    let series: Vec<Series> = lines
        .iter()
        .map(|l| Series {
            name: l.name.clone(),
            color: l.color,
            dash: l.dash,
            points: l
                .points
                .iter()
                .map(|(ms, r, s)| [*ms as f64, r + s])
                .collect(),
        })
        .collect();
    charts::line_chart(
        ui,
        &format!("{id}-all"),
        &series,
        speed,
        Chart {
            tall: true,
            legend: false,
            max: None,
        },
    );
    ui.horizontal_wrapped(|ui| {
        for l in &lines {
            ui.label(RichText::new("━").color(l.color));
            if ui
                .link(clean(&l.name))
                .on_hover_text("Show its connections")
                .clicked()
            {
                app.acts.push(Act::Traffic(l.name.clone()));
            }
        }
        if lines.len() < servers.len() {
            ui.label(quiet(format!(
                "RX + TX, the {} busiest of {}",
                lines.len(),
                servers.len()
            )));
        } else {
            ui.label(quiet("RX + TX"));
        }
    });
}

/// The total of a server, and a line for each of its connections.
fn split(app: &mut App, ui: &mut Ui, id: &str, server: &Value) {
    let node = server.s("node").to_string();
    let machines = app.traffic.data.get(&node).cloned().unwrap_or_default();
    if machines.is_empty() {
        ui.label(quiet("No traffic yet."));
        return;
    }
    let to = |host: &str| server.list("tailnet").iter().find(|t| t.s("host") == host);
    let total = sum(machines.values());
    let dark = ui.visuals().dark_mode;
    let lines = machines
        .iter()
        .map(|(host, points)| {
            let name = to(host).map_or(host.clone(), |t| t.s("peer").to_string());
            (name, host.clone(), points.clone())
        })
        .collect();
    let slots = app.traffic.slots.entry(node.clone()).or_default();
    let lines = dress(slots, dark, lines);
    let max = lines
        .iter()
        .flat_map(|l| &l.points)
        .fold(0.0, |most: f64, p| most.max(p.1).max(p.2));
    let column = |points: &[Point], which: usize| -> Vec<[f64; 2]> {
        points
            .iter()
            .map(|p| [p.0 as f64, if which == 1 { p.1 } else { p.2 }])
            .collect()
    };
    ui.label(RichText::new("Total").strong());
    let totals = [("RX", 1, "one"), ("TX", 2, "two")].map(|(name, which, color)| Series {
        name: name.into(),
        color: fmt::series(dark, color),
        dash: Dash::Solid,
        points: column(&total, which),
    });
    charts::line_chart(
        ui,
        &format!("{id}-{node}-total"),
        &totals,
        speed,
        Chart::default(),
    );
    for (title, which) in [("RX by connection", 1), ("TX by connection", 2)] {
        ui.label(RichText::new(title).strong());
        let series: Vec<Series> = lines
            .iter()
            .map(|l| Series {
                name: l.name.clone(),
                color: l.color,
                dash: l.dash,
                points: column(&l.points, which),
            })
            .collect();
        let chart = Chart {
            tall: false,
            legend: false,
            max: Some(max),
        };
        charts::line_chart(ui, &format!("{id}-{node}-{which}"), &series, speed, chart);
    }
    if lines.len() < machines.len() {
        ui.label(quiet(format!(
            "The {} busiest of {} connections.",
            lines.len(),
            machines.len()
        )));
    }
    egui::Grid::new(("connections", id))
        .striped(true)
        .spacing([16.0, 4.0])
        .show(ui, |ui| {
            for title in ["Connection", "Path", "RX total", "TX total"] {
                ui.label(quiet(title));
            }
            ui.end_row();
            for l in &lines {
                let t = to(&l.host);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("━").color(l.color));
                    ui.label(clean(&l.name)).on_hover_text(&l.host);
                });
                ui.label(t.map_or("–".into(), tailnet_path));
                ui.label(t.map_or("–".into(), |t| bytes(t.f("received"))));
                ui.label(t.map_or("–".into(), |t| bytes(t.f("sent"))));
                ui.end_row();
            }
        });
}
