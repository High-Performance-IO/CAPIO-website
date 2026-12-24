//! The network: the map of the servers and of the links between them, and their speeds.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use eframe::egui::{self, Color32, Pos2, Rect, RichText, Stroke, Ui, Vec2};
use serde_json::Value;

use super::canvas::{self, Camera};
use super::fmt::{self, Json, Tone, clean, count, latency, panel, panel_with, quiet, rate};
use super::monitor::state_of;
use super::{Act, App, Detail, Look, traffic};

/// Over this many servers, the speeds show when a server is hovered.
const CROWD: usize = 6;

/// What is known of the link between two servers.
pub struct LinkInfo<'a> {
    pub there: Option<&'a Value>,
    pub back: Option<&'a Value>,
    /// How the tailnet goes between them, as one of the ends tells.
    pub tailnet: Option<&'a Value>,
    pub rates: Vec<f64>,
    pub relayed: bool,
    pub us: Option<f64>,
    pub error: Option<String>,
    /// One of them does not see the other.
    pub apart: bool,
}

fn same(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

pub fn link<'a>(look: &'a Look, a: &str, b: &str) -> LinkInfo<'a> {
    let links = look.list("links");
    let find = |from: &str, to: &str| {
        links
            .iter()
            .find(|l| l.s("from") == from && l.s("to") == to)
    };
    let (there, back) = (find(a, b), find(b, a));
    let both: Vec<&Value> = [there, back].into_iter().flatten().collect();
    let rates: Vec<f64> = both
        .iter()
        .filter(|l| l.has("probe"))
        .map(|l| l["probe"].f("mbit_s"))
        .collect();
    let server = |name: &str| look.list("servers").iter().find(|s| s.s("node") == name);
    // each end tells its own path: one that is direct is enough, since an idle end tells none
    let ends: Vec<&Value> = [(a, b), (b, a)]
        .into_iter()
        .filter_map(|(from, to)| {
            server(from)?
                .list("tailnet")
                .iter()
                .find(|p| same(p.s("peer"), to))
        })
        .collect();
    let tailnet = (ends.iter().find(|t| !t.s("direct").is_empty()))
        .or_else(|| ends.iter().find(|t| !t.s("relay").is_empty()))
        .or(ends.first())
        .copied();
    let sees = |from: &str, to: &str| {
        server(from)
            .is_none_or(|s| s["sees"].is_null() || fmt::strings(s.list("sees")).contains(&to))
    };
    let trips: Vec<f64> = both
        .iter()
        .filter(|l| l.has("ping"))
        .map(|l| l["ping"].f("rtt_us_median"))
        .collect();
    LinkInfo {
        there,
        back,
        tailnet,
        rates,
        relayed: tailnet
            .is_some_and(|t| t.b("online") && t.s("direct").is_empty() && !t.s("relay").is_empty()),
        us: (!trips.is_empty()).then(|| trips.iter().sum::<f64>() / trips.len() as f64),
        error: both
            .iter()
            .find_map(|l| l["error"].as_str().map(String::from)),
        apart: !sees(a, b) || !sees(b, a),
    }
}

/// The range of the bandwidths that were measured.
pub fn rates(values: &[f64]) -> String {
    let low = values.iter().copied().fold(f64::INFINITY, f64::min);
    let high = values.iter().copied().fold(0.0, f64::max);
    if high <= low * 1.1 {
        return rate(high);
    }
    let (from, to) = (rate(low), rate(high));
    let (number, unit) = from.split_once(' ').unwrap_or((&from, ""));
    if to.ends_with(&format!(" {unit}")) {
        format!("{number} – {to}")
    } else {
        format!("{from} – {to}")
    }
}

pub fn tailnet_path(t: &Value) -> String {
    if !t.b("online") {
        "offline".into()
    } else if !t.s("direct").is_empty() {
        "direct".into()
    } else if !t.s("relay").is_empty() {
        format!("relayed by {}", t.s("relay"))
    } else {
        "no path yet".into()
    }
}

// ---- the map

#[derive(Default)]
pub struct MapState {
    /// The servers that the places are of.
    names: Vec<String>,
    places: HashMap<String, Pos2>,
    camera: Camera,
}

struct Node {
    name: String,
    tone: Tone,
    live: bool,
    blocked: i64,
    lines: Vec<String>,
    relayed: bool,
    note: String,
}

#[derive(PartialEq)]
enum LinkState {
    Fine,
    Relayed,
    Apart,
    Failed,
}

struct Edge {
    a: String,
    b: String,
    us: Option<f64>,
    lines: Vec<String>,
    state: LinkState,
    title: String,
}

/// How long a link wants to be: a slower one is longer.
fn wanted(us: Option<f64>) -> f32 {
    match us {
        None => 200.0,
        Some(us) => 175.0 + 25.0 * (us / 1000.0).log10().max(0.0) as f32,
    }
}

/// Places for the servers that answer, by the forces between them: they push each other away, and
/// their links pull them to their length.
fn arrange(names: &[String], edges: &[Edge]) -> HashMap<String, Pos2> {
    let n = names.len();
    let radius = 120.0 + 30.0 * n as f32;
    let mut at: Vec<Vec2> = (0..n)
        .map(|i| {
            let turn = std::f32::consts::TAU * i as f32 / n.max(1) as f32 + 0.4;
            Vec2::new(turn.cos(), turn.sin()) * radius
        })
        .collect();
    let index: HashMap<&str, usize> = names
        .iter()
        .enumerate()
        .map(|(i, name)| (name.as_str(), i))
        .collect();
    let springs: Vec<(usize, usize, f32)> = edges
        .iter()
        .filter_map(|e| {
            Some((
                *index.get(e.a.as_str())?,
                *index.get(e.b.as_str())?,
                wanted(e.us),
            ))
        })
        .collect();
    let mut heat = 30.0;
    for _ in 0..400 {
        let mut push = vec![Vec2::ZERO; n];
        for i in 0..n {
            for j in i + 1..n {
                let mut d = at[i] - at[j];
                if d.length() < 1.0 {
                    d = Vec2::new(1.0, 0.5);
                }
                let force = d.normalized() * (200.0 * 200.0 / d.length().max(10.0)) * 0.05;
                push[i] += force;
                push[j] -= force;
            }
        }
        for (i, j, length) in &springs {
            let d = at[*j] - at[*i];
            let force = d.normalized() * (d.length() - length) * 0.1;
            push[*i] += force;
            push[*j] -= force;
        }
        for i in 0..n {
            let step = push[i];
            at[i] += step.normalized() * step.length().min(heat);
        }
        heat = (heat * 0.99).max(1.0);
    }
    names
        .iter()
        .cloned()
        .zip(at.into_iter().map(|v| v.to_pos2()))
        .collect()
}

/// The map of the servers; `id` tells the maps apart.
pub fn map(app: &mut App, ui: &mut Ui, look: &Look, id: &'static str) {
    let servers = look.list("servers");
    let mut nodes: Vec<Node> = servers
        .iter()
        .map(|s| {
            let (_, word, tone) = state_of(s.s("state"));
            let live = s.has("info");
            let mut lines = Vec::new();
            if live {
                lines.push(count(s.i("apps") as usize, "app"));
                if s.i("blocked") > 0 {
                    lines.push(format!("{} blocked", s.i("blocked")));
                }
            } else {
                lines.push(word.to_string());
            }
            Node {
                name: s.s("node").to_string(),
                tone,
                live,
                blocked: s.i("blocked"),
                lines,
                relayed: false,
                note: String::new(),
            }
        })
        .collect();
    let up: Vec<String> = nodes
        .iter()
        .filter(|n| n.live)
        .map(|n| n.name.clone())
        .collect();
    let mut edges = Vec::new();
    let mut relays: BTreeMap<&str, Vec<String>> =
        up.iter().map(|n| (n.as_str(), Vec::new())).collect();
    for (i, a) in up.iter().enumerate() {
        for b in &up[i + 1..] {
            let l = link(look, a, b);
            let mut lines = Vec::new();
            if l.apart {
                lines.push("not connected".to_string());
            } else if l.error.is_some() {
                lines.push("failed".to_string());
            } else {
                lines.extend(l.us.map(latency));
                if !l.rates.is_empty() {
                    lines.push(rates(&l.rates));
                }
            }
            if l.relayed {
                let relay = l
                    .tailnet
                    .map(|t| t.s("relay").to_string())
                    .unwrap_or_default();
                if let Some(r) = relays.get_mut(a.as_str()) {
                    r.push(relay.clone());
                }
                if let Some(r) = relays.get_mut(b.as_str()) {
                    r.push(relay);
                }
            }
            let route = l
                .tailnet
                .map(|t| format!(", {}", tailnet_path(t)))
                .unwrap_or_default();
            let measured = if lines.is_empty() {
                "not measured".to_string()
            } else {
                lines.join(", ")
            };
            edges.push(Edge {
                a: a.clone(),
                b: b.clone(),
                us: l.us,
                state: if l.apart {
                    LinkState::Apart
                } else if l.error.is_some() {
                    LinkState::Failed
                } else if l.relayed {
                    LinkState::Relayed
                } else {
                    LinkState::Fine
                },
                title: format!("{a} – {b}: {measured}{route}"),
                lines,
            });
        }
    }
    // A server is behind a relay when most of its links are relayed.
    for n in nodes.iter_mut().filter(|n| n.live) {
        let over = &relays[n.name.as_str()];
        n.relayed = over.len() as f32 > (up.len() as f32 - 1.0) / 2.0;
        if !over.is_empty() {
            let by: BTreeSet<&String> = over.iter().collect();
            let by: Vec<&str> = by.into_iter().map(String::as_str).collect();
            n.note = format!(
                "{} of {} relayed by {}",
                over.len(),
                count(up.len() - 1, "link"),
                by.join(", ")
            );
        }
    }
    let entries: Vec<(String, String)> = servers
        .iter()
        .filter(|s| s.has("info") && s.b("direct"))
        .map(|s| {
            let via = s.s("via");
            let label = via
                .strip_prefix("mtcl:")
                .map(|r| format!("mtcl {r}"))
                .or_else(|| via.strip_prefix("tailnet:").map(|r| format!("tailnet {r}")))
                .unwrap_or(via.to_string());
            (s.s("node").to_string(), label)
        })
        .collect();

    let state = app.maps.entry(id).or_default();
    let names: Vec<String> = nodes.iter().map(|n| n.name.clone()).collect();
    if state.names != names {
        state.places = arrange(&up, &edges);
        // the servers that do not answer, in a row below the others
        let bottom = state.places.values().map(|p| p.y).fold(0.0, f32::max) + 110.0;
        let off: Vec<&Node> = nodes.iter().filter(|n| !n.live).collect();
        for (i, n) in off.iter().enumerate() {
            let x = (i as f32 - (off.len() as f32 - 1.0) / 2.0) * 120.0;
            state.places.insert(n.name.clone(), Pos2::new(x, bottom));
        }
        // the monitor, beside the servers it reaches directly
        for (i, (node, _)) in entries.iter().enumerate() {
            let near = state.places.get(node).copied().unwrap_or_default();
            let center = state
                .places
                .values()
                .fold(Vec2::ZERO, |sum, p| sum + p.to_vec2())
                / state.places.len().max(1) as f32;
            let away = (near.to_vec2() - center).normalized();
            let away = if away.is_finite() && away != Vec2::ZERO {
                away
            } else {
                Vec2::new(1.0, 0.0)
            };
            state
                .places
                .insert(format!("\nmonitor {i}"), near + away * 150.0);
        }
        state.names = names;
        state.camera.moved = false;
    }
    let height = if id == "big" { 520.0 } else { 380.0 };
    let size = Vec2::new(ui.available_width(), height);
    let (response, rect) = canvas::canvas(ui, size, &mut state.camera);
    let bounds = Rect::from_points(&state.places.values().copied().collect::<Vec<_>>())
        .expand2(Vec2::new(70.0, 30.0));
    if !state.camera.moved && !state.places.is_empty() {
        state.camera.fit(rect, bounds, 1.25);
    }
    let camera = state.camera;
    let place = |name: &str| state.places.get(name).map(|p| camera.to_screen(rect, *p));
    let painter = ui.painter_at(rect);
    let dark = ui.visuals().dark_mode;
    let ink = ui.visuals().text_color();
    let weak = ui.visuals().weak_text_color();
    let edge_color = if dark {
        Color32::from_gray(110)
    } else {
        Color32::from_gray(170)
    };
    let relay_color = fmt::series(dark, "four");
    let bad = fmt::tone(ui, Tone::Bad);
    let hover = response.hover_pos();
    let crowded = up.len() > CROWD;
    let font = egui::FontId::proportional(11.0 * camera.scale.clamp(0.7, 1.3));
    let mut tip: Option<String> = None;
    let mut clicked: Option<Act> = None;
    let mut hovered_node: Option<String> = None;
    let node_size = Vec2::new(120.0, 38.0) * camera.scale;
    for n in &nodes {
        if let (Some(p), Some(h)) = (place(&n.name), hover)
            && Rect::from_center_size(p, node_size).contains(h)
        {
            hovered_node = Some(n.name.clone());
        }
    }
    for (i, (node, label)) in entries.iter().enumerate() {
        let (Some(a), Some(b)) = (place(node), place(&format!("\nmonitor {i}"))) else {
            continue;
        };
        canvas::dashed(&painter, a, b, Stroke::new(1.5, fmt::accent(ui)), 2.0, 3.0);
        let r = Rect::from_center_size(b, Vec2::new(110.0, 34.0) * camera.scale);
        painter.rect(
            r,
            10.0,
            fmt::soft(ui, Tone::Plain).gamma_multiply(0.5),
            Stroke::new(1.0, fmt::accent(ui)),
            egui::StrokeKind::Inside,
        );
        painter.text(
            r.center(),
            egui::Align2::CENTER_CENTER,
            format!("monitor\n{label}"),
            font.clone(),
            fmt::accent(ui),
        );
    }
    for e in &edges {
        let (Some(a), Some(b)) = (place(&e.a), place(&e.b)) else {
            continue;
        };
        let (color, dash) = match e.state {
            LinkState::Fine => (edge_color, false),
            LinkState::Relayed => (relay_color, true),
            LinkState::Apart => (bad, true),
            LinkState::Failed => (bad, false),
        };
        let stroke = Stroke::new(1.5, color);
        if dash {
            canvas::dashed(&painter, a, b, stroke, 6.0, 4.0);
        } else {
            painter.line_segment([a, b], stroke);
        }
        let near = hover.is_some_and(|h| hovered_node.is_none() && canvas::distance(h, a, b) < 6.0);
        let shown = !crowded
            || near
            || hovered_node
                .as_ref()
                .is_some_and(|h| *h == e.a || *h == e.b);
        if shown && !e.lines.is_empty() {
            let middle = a + (b - a) * 0.5;
            let text = e.lines.join("\n");
            let galley = painter.layout_no_wrap(text, font.clone(), ink);
            let r = Rect::from_center_size(middle, galley.size() + Vec2::splat(4.0));
            painter.rect_filled(r, 3.0, ui.visuals().faint_bg_color.gamma_multiply(0.9));
            painter.galley(r.min + Vec2::splat(2.0), galley, ink);
        }
        if near {
            tip = Some(e.title.clone());
            if response.clicked() {
                clicked = Some(Act::Open(Detail::Link(e.a.clone(), e.b.clone())));
            }
        }
    }
    for n in &nodes {
        let Some(p) = place(&n.name) else { continue };
        let r = Rect::from_center_size(p, node_size);
        let mut border = match n.tone {
            Tone::Good if n.blocked > 0 => fmt::tone(ui, Tone::Warn),
            tone => fmt::tone(ui, tone),
        };
        if !n.live {
            border = weak;
        }
        let fill = if n.live {
            ui.visuals().extreme_bg_color
        } else {
            ui.visuals().faint_bg_color
        };
        if n.relayed {
            painter.rect_stroke(
                r.expand(4.0),
                8.0,
                Stroke::new(1.5, relay_color),
                egui::StrokeKind::Outside,
            );
        }
        if n.live {
            painter.rect(
                r,
                6.0,
                fill,
                Stroke::new(1.5, border),
                egui::StrokeKind::Inside,
            );
        } else {
            painter.rect_filled(r, 6.0, fill);
            let corners = [
                r.left_top(),
                r.right_top(),
                r.right_bottom(),
                r.left_bottom(),
                r.left_top(),
            ];
            for pair in corners.windows(2) {
                canvas::dashed(
                    &painter,
                    pair[0],
                    pair[1],
                    Stroke::new(1.0, border),
                    3.0,
                    3.0,
                );
            }
        }
        let name: String = clean(&n.name).chars().take(18).collect();
        let text = format!("{name}\n{}", n.lines.join(", "));
        let color = if n.live { ink } else { weak };
        painter.text(
            r.center(),
            egui::Align2::CENTER_CENTER,
            text,
            font.clone(),
            color,
        );
        if hovered_node.as_ref() == Some(&n.name) {
            let mut text = n.name.clone();
            if !n.note.is_empty() {
                text += &format!("\n{}", n.note);
            }
            tip = Some(text);
            if response.clicked() {
                clicked = Some(Act::Open(Detail::Server(n.name.clone())));
            }
        }
    }
    if let Some(tip) = tip {
        response.clone().on_hover_text_at_pointer(tip);
    }
    if hovered_node.is_some() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if canvas::controls(ui, rect, &mut state.camera) {
        state.camera.fit(rect, bounds, 1.25);
    }
    app.acts.extend(clicked);
    // the legend
    ui.horizontal_wrapped(|ui| {
        let key = |ui: &mut Ui, color: Color32, text: &str| {
            ui.label(RichText::new("━").color(color));
            ui.label(quiet(text));
        };
        key(ui, edge_color, "connected");
        if edges.iter().any(|e| e.state == LinkState::Apart) {
            key(ui, bad, "not connected");
        }
        if edges.iter().any(|e| e.state == LinkState::Relayed) {
            key(ui, relay_color, "relayed link");
            if nodes.iter().any(|n| n.relayed) {
                ui.label(RichText::new("▢").color(relay_color));
                ui.label(quiet("behind a relay"))
                    .on_hover_text("Most links of the server go through a relay");
            }
        }
        if !entries.is_empty() {
            key(ui, fmt::accent(ui), "monitor entry point");
        }
        if nodes.iter().any(|n| !n.live) {
            ui.label(quiet("⬚ no server"));
        }
        if crowded {
            ui.label(quiet("Hover a server for its link speeds"));
        }
        ui.label(quiet("Drag to pan, Ctrl+wheel to zoom"));
    });
}

/// The speeds from the server of the row to the one of the column.
pub fn matrix(app: &mut App, ui: &mut Ui, look: &Look) {
    let nodes: Vec<String> = look
        .live()
        .iter()
        .map(|s| s.s("node").to_string())
        .collect();
    if nodes.len() < 2 {
        ui.label(quiet("Needs two servers up."));
        return;
    }
    let level = |us: f64| match us {
        us if us < 1000.0 => 0,
        us if us < 10000.0 => 1,
        us if us < 60000.0 => 2,
        _ => 3,
    };
    let dark = ui.visuals().dark_mode;
    let levels = [
        fmt::series(dark, "green"),
        fmt::series(dark, "three"),
        fmt::series(dark, "yellow"),
        fmt::series(dark, "two"),
    ];
    let links = look.list("links");
    let find = |from: &str, to: &str| {
        links
            .iter()
            .find(|l| l.s("from") == from && l.s("to") == to)
    };
    let mut any_relayed = false;
    egui::ScrollArea::horizontal()
        .id_salt("matrix")
        .show(ui, |ui| {
            egui::Grid::new("matrix")
                .spacing([10.0, 6.0])
                .show(ui, |ui| {
                    ui.label(quiet("from ↓ to →"));
                    for n in &nodes {
                        ui.label(RichText::new(clean(n)).strong());
                    }
                    ui.end_row();
                    for from in &nodes {
                        ui.label(RichText::new(clean(from)).strong());
                        for to in &nodes {
                            if from == to {
                                ui.label("");
                                continue;
                            }
                            let own = find(from, to);
                            let trip = own
                                .filter(|l| l.has("ping"))
                                .or_else(|| find(to, from).filter(|l| l.has("ping")));
                            let error = own.and_then(|l| l["error"].as_str());
                            let l = link(look, from, to);
                            any_relayed |= l.relayed;
                            let mut text = match (error, trip) {
                                (Some(_), _) => {
                                    RichText::new("failed").color(fmt::tone(ui, Tone::Bad))
                                }
                                (None, Some(trip)) => {
                                    let us = trip["ping"].f("rtt_us_median");
                                    RichText::new(latency(us)).strong().color(levels[level(us)])
                                }
                                (None, None) => RichText::new("–"),
                            };
                            if let Some(probe) = own.filter(|l| l.has("probe")) {
                                text = RichText::new(format!(
                                    "{}  {}",
                                    text.text(),
                                    rate(probe["probe"].f("mbit_s"))
                                ))
                                .color(
                                    trip.map_or(ui.visuals().text_color(), |t| {
                                        levels[level(t["ping"].f("rtt_us_median"))]
                                    }),
                                );
                            }
                            let mut response = ui.link(text);
                            if l.relayed {
                                response = response
                                    .on_hover_text(l.tailnet.map(tailnet_path).unwrap_or_default());
                            }
                            if response.clicked() {
                                app.acts
                                    .push(Act::Open(Detail::Link(from.clone(), to.clone())));
                            }
                        }
                        ui.end_row();
                    }
                });
        });
    ui.horizontal_wrapped(|ui| {
        ui.label(quiet("Latency:"));
        for (i, text) in ["< 1 ms", "< 10 ms", "< 60 ms", "≥ 60 ms"]
            .iter()
            .enumerate()
        {
            ui.label(RichText::new("■").color(levels[i]));
            ui.label(quiet(*text));
        }
        if any_relayed {
            ui.label(quiet("hover a relayed link for its path"));
        }
        if !links.iter().any(|l| l.has("probe")) {
            ui.label(quiet("Bandwidth not measured yet"));
        }
    });
}

pub fn view(app: &mut App, ui: &mut Ui, look: &Look) {
    panel_with(
        ui,
        "Network topology",
        app,
        |_, _| {},
        |ui, app| map(app, ui, look, "big"),
    );
    ui.add_space(8.0);
    panel(ui, "Server link speeds", |_| {}, |ui| matrix(app, ui, look));
    if traffic::has_traffic(look) {
        ui.add_space(8.0);
        traffic::panel(app, ui, look, "network");
    }
}
