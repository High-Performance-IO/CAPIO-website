//! The network: the map of the servers and of the links between them, and their speeds.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use eframe::egui::{self, Color32, Pos2, Rect, RichText, Stroke, Ui, Vec2};
use serde_json::Value;

use super::canvas::{self, Camera};
use super::fmt::{self, Json, Tone, clean, count, latency, panel, panel_with, quiet, rate};
use super::monitor::state_of;
use super::{Act, App, Detail, Look, traffic};
use crate::monitor::MONITOR;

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
    /// Where each box was drawn last, to find the one that a drag starts on.
    hits: Vec<(String, Rect)>,
    /// The box that the user drags, if a drag started on one.
    dragging: Option<String>,
}

/// The place of the monitor among those of the servers: no server has such a name.
const PLACE_OF_MONITOR: &str = "\nmonitor";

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
        // the monitor, one, to the left of the servers, which it joins with lines
        if !entries.is_empty() {
            let points: Vec<Pos2> = state.places.values().copied().collect();
            let around = Rect::from_points(&points);
            let at = Pos2::new(around.left() - 230.0, around.center().y);
            state.places.insert(PLACE_OF_MONITOR.to_string(), at);
        }
        state.names = names;
        state.camera.moved = false;
    }
    let dark = ui.visuals().dark_mode;
    let edge_color = if dark {
        Color32::from_gray(110)
    } else {
        Color32::from_gray(170)
    };
    let relay_color = fmt::series(dark, "four");
    let bad = fmt::tone(ui, Tone::Bad);
    let crowded = up.len() > CROWD;
    // the legend first: the drawing below takes all the room that is left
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
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let hint = if crowded {
                "Hover a server for its links · drag a box to move it, or the rest to pan · Ctrl+wheel to zoom"
            } else {
                "Drag a box to move it, or the rest to pan · Ctrl+wheel to zoom"
            };
            ui.label(
                RichText::new(hint)
                    .small()
                    .color(ui.visuals().weak_text_color()),
            );
        });
    });
    ui.add_space(6.0);
    // as wide as the panel, and high in proportion, so that the graph fills it
    let width = ui.available_width();
    let height = if id == "big" {
        (width * 0.55).clamp(380.0, 680.0)
    } else {
        (width * 0.42).clamp(300.0, 480.0)
    };
    let (response, rect) =
        canvas::canvas_with(ui, Vec2::new(width, height), &mut state.camera, false);
    // a drag moves the box that it starts on, or else the whole drawing
    if response.drag_started() {
        let origin = ui.input(|i| i.pointer.press_origin());
        state.dragging = origin.and_then(|origin| {
            let hit = state.hits.iter().rev().find(|(_, r)| r.contains(origin));
            hit.map(|(name, _)| name.clone())
        });
    }
    if response.dragged() {
        let delta = response.drag_delta();
        let scale = state.camera.scale;
        match state
            .dragging
            .as_ref()
            .and_then(|name| state.places.get_mut(name))
        {
            Some(place) => *place += delta / scale,
            None => state.camera.offset += delta,
        }
        state.camera.moved = true;
    }
    if response.drag_stopped() {
        state.dragging = None;
    }
    let bounds = Rect::from_points(&state.places.values().copied().collect::<Vec<_>>())
        .expand2(Vec2::new(90.0, 40.0));
    if !state.camera.moved && !state.places.is_empty() {
        state.camera.fit(rect, bounds, 1.4);
    }
    let camera = state.camera;
    let place = |name: &str| state.places.get(name).map(|p| camera.to_screen(rect, *p));
    let painter = ui.painter_at(rect);
    let ink = ui.visuals().text_color();
    let weak = ui.visuals().weak_text_color();
    let hover = response.hover_pos();
    // the text grows and shrinks with the drawing, within what stays readable
    let zoom = camera.scale.clamp(0.6, 1.5);
    let name_font = super::style::title(12.0 * zoom);
    let small_font = egui::FontId::proportional(10.5 * zoom);
    let pad = Vec2::new(10.0, 5.0) * zoom;
    // each box is as large as its text
    struct Boxed {
        rect: Rect,
        top: std::sync::Arc<egui::Galley>,
        bottom: Option<std::sync::Arc<egui::Galley>>,
    }
    let boxed = |center: Pos2, top: String, bottom: String, top_color, bottom_color| {
        let top = painter.layout_no_wrap(top, name_font.clone(), top_color);
        let bottom = (!bottom.is_empty())
            .then(|| painter.layout_no_wrap(bottom, small_font.clone(), bottom_color));
        let text = Vec2::new(
            top.size()
                .x
                .max(bottom.as_ref().map_or(0.0, |b| b.size().x)),
            top.size().y + bottom.as_ref().map_or(0.0, |b| b.size().y),
        );
        let rect = Rect::from_center_size(center, text + pad * 2.0);
        Boxed { rect, top, bottom }
    };
    let write = |b: &Boxed| {
        let x = b.rect.center().x;
        let y = b.rect.top() + pad.y;
        painter.galley(Pos2::new(x - b.top.size().x / 2.0, y), b.top.clone(), ink);
        if let Some(bottom) = &b.bottom {
            let y = y + b.top.size().y;
            painter.galley(
                Pos2::new(x - bottom.size().x / 2.0, y),
                bottom.clone(),
                weak,
            );
        }
    };
    let boxes: Vec<(&Node, Boxed)> = nodes
        .iter()
        .filter_map(|n| {
            let name: String = clean(&n.name).chars().take(24).collect();
            let color = if n.live { ink } else { weak };
            Some((
                n,
                boxed(place(&n.name)?, name, n.lines.join(" · "), color, weak),
            ))
        })
        .collect();
    let hovered_node: Option<String> = hover.and_then(|h| {
        let found = boxes.iter().find(|(_, b)| b.rect.contains(h));
        found.map(|(n, _)| n.name.clone())
    });
    let mut tip: Option<String> = None;
    let mut clicked: Option<Act> = None;
    for e in &edges {
        let (Some(a), Some(b)) = (place(&e.a), place(&e.b)) else {
            continue;
        };
        let touches = hovered_node
            .as_ref()
            .is_some_and(|h| *h == e.a || *h == e.b);
        let (mut color, dash) = match e.state {
            LinkState::Fine => (edge_color, false),
            LinkState::Relayed => (relay_color, true),
            LinkState::Apart => (bad, true),
            LinkState::Failed => (bad, false),
        };
        if hovered_node.is_some() && !touches {
            color = color.gamma_multiply(0.25); // the links of the server under the pointer stand out
        }
        let stroke = Stroke::new(if touches { 2.0 } else { 1.3 }, color);
        if dash {
            canvas::dashed(&painter, a, b, stroke, 6.0, 4.0);
        } else {
            painter.line_segment([a, b], stroke);
        }
        let near = hover.is_some_and(|h| hovered_node.is_none() && canvas::distance(h, a, b) < 6.0);
        if (!crowded || near || touches) && !e.lines.is_empty() {
            let galley = painter.layout_no_wrap(e.lines.join("\n"), small_font.clone(), ink);
            let r = Rect::from_center_size(a + (b - a) * 0.5, galley.size() + Vec2::splat(6.0));
            painter.rect_filled(r, 4.0, ui.visuals().extreme_bg_color.gamma_multiply(0.92));
            painter.galley(r.min + Vec2::splat(3.0), galley, ink);
        }
        if near {
            tip = Some(e.title.clone());
            if response.clicked() {
                clicked = Some(Act::Open(Detail::Link(e.a.clone(), e.b.clone())));
            }
        }
    }
    // the monitor: one box, with a line to each server that it reaches directly
    let mut monitor_rect = None;
    let links = look.list("links");
    let monitor_latency = |node: &str| {
        let link = links
            .iter()
            .find(|l| l.s("from") == MONITOR && l.s("to") == node)?;
        link.has("ping")
            .then(|| latency(link["ping"].f("rtt_us_median")))
    };
    let monitor_hovered = hover.is_some_and(|h| {
        state
            .hits
            .iter()
            .any(|(name, r)| name == PLACE_OF_MONITOR && r.contains(h))
    });
    if let Some(at) = place(PLACE_OF_MONITOR) {
        for (node, _) in &entries {
            if let Some(server) = place(node)
                && let Some(text) = monitor_latency(node)
                && (!crowded || monitor_hovered || hovered_node.as_deref() == Some(node))
            {
                let galley = painter.layout_no_wrap(text, small_font.clone(), fmt::accent(ui));
                let middle = at + (server - at) * 0.5;
                let r = Rect::from_center_size(middle, galley.size() + Vec2::splat(6.0));
                painter.rect_filled(r, 4.0, ui.visuals().extreme_bg_color.gamma_multiply(0.92));
                painter.galley(r.min + Vec2::splat(3.0), galley, fmt::accent(ui));
            }
            if let Some(server) = place(node) {
                canvas::dashed(
                    &painter,
                    at,
                    server,
                    Stroke::new(1.2, fmt::accent(ui).gamma_multiply(0.55)),
                    2.0,
                    3.0,
                );
            }
        }
        let kinds: BTreeSet<&str> = entries
            .iter()
            .filter_map(|(_, label)| label.split_whitespace().next())
            .collect();
        let kinds = kinds.into_iter().collect::<Vec<_>>().join(" · ");
        let mark = boxed(at, "monitor".into(), kinds, fmt::accent(ui), weak);
        painter.rect(
            mark.rect,
            mark.rect.height() / 2.0,
            ui.visuals().extreme_bg_color,
            Stroke::new(1.5, fmt::accent(ui)),
            egui::StrokeKind::Inside,
        );
        let x = mark.rect.center().x;
        let y = mark.rect.top() + pad.y;
        painter.galley(
            Pos2::new(x - mark.top.size().x / 2.0, y),
            mark.top.clone(),
            fmt::accent(ui),
        );
        if let Some(bottom) = &mark.bottom {
            let y = y + mark.top.size().y;
            painter.galley(
                Pos2::new(x - bottom.size().x / 2.0, y),
                bottom.clone(),
                weak,
            );
        }
        if hover.is_some_and(|h| mark.rect.contains(h)) {
            let lines: Vec<String> = entries
                .iter()
                .map(|(node, label)| match monitor_latency(node) {
                    Some(trip) => format!("{node} at {label}, {trip}"),
                    None => format!("{node} at {label}"),
                })
                .collect();
            tip = Some(format!("This monitor reaches\n{}", lines.join("\n")));
        }
        monitor_rect = Some(mark.rect);
    }
    for (n, b) in &boxes {
        let r = b.rect;
        let border = match (n.live, n.tone) {
            (false, _) => weak,
            (true, Tone::Good) if n.blocked > 0 => fmt::tone(ui, Tone::Warn),
            (true, tone) => fmt::tone(ui, tone),
        };
        let hovered = hovered_node.as_ref() == Some(&n.name);
        if n.relayed {
            painter.rect_stroke(
                r.expand(4.0),
                9.0,
                Stroke::new(1.5, relay_color),
                egui::StrokeKind::Outside,
            );
        }
        if n.live {
            let fill = ui.visuals().extreme_bg_color;
            let width = if hovered { 2.5 } else { 1.5 };
            painter.rect(
                r,
                7.0,
                fill,
                Stroke::new(width, border),
                egui::StrokeKind::Inside,
            );
        } else {
            painter.rect_filled(r, 7.0, ui.visuals().faint_bg_color);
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
        write(b);
        if hovered {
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
    let hits: Vec<(String, Rect)> = boxes
        .iter()
        .map(|(n, b)| (n.name.clone(), b.rect))
        .chain(monitor_rect.map(|r| (PLACE_OF_MONITOR.to_string(), r)))
        .collect();
    let over_box = hover.is_some_and(|h| hits.iter().any(|(_, r)| r.contains(h)));
    if state.dragging.is_some() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    } else if over_box {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
    }
    state.hits = hits;
    if canvas::controls(ui, rect, &mut state.camera) {
        state.camera.fit(rect, bounds, 1.4);
    }
    app.acts.extend(clicked);
}

/// What the names have in common at their start, up to a separator such as the `-` of
/// `broadwell-045`: the columns show only the rest, so that the table fits.
fn shared_prefix(names: &[String]) -> String {
    let Some(first) = names.first() else {
        return String::new();
    };
    let mut length = first.len();
    for name in &names[1..] {
        length = first
            .bytes()
            .zip(name.bytes())
            .take(length)
            .take_while(|(a, b)| a == b)
            .count();
    }
    let common = &first[..length];
    // only whole parts: broadwell-0 would leave 45, 46, which read as numbers of their own
    match common.rfind(['-', '_', '.']) {
        Some(at) if names.iter().all(|name| name.len() > at + 1) => common[..=at].to_string(),
        _ => String::new(),
    }
}

/// The speeds from the server of the row to the one of the column.
pub fn matrix(app: &mut App, ui: &mut Ui, look: &Look) {
    let nodes: Vec<String> = look
        .live()
        .iter()
        .map(|s| s.s("node").to_string())
        .collect();
    if nodes.is_empty() {
        ui.label(quiet("Needs a server up."));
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
    let shared = shared_prefix(&nodes);
    egui::ScrollArea::horizontal()
        .id_salt("matrix")
        .show(ui, |ui| {
            egui::Grid::new("matrix")
                .spacing([10.0, 6.0])
                .show(ui, |ui| {
                    ui.label(quiet("from ↓ to →"));
                    for n in &nodes {
                        let short = n.strip_prefix(shared.as_str()).unwrap_or(n);
                        ui.label(RichText::new(clean(short)).strong())
                            .on_hover_text(clean(n));
                    }
                    ui.end_row();
                    // the latency from this monitor: the bandwidth is the servers' own
                    if links.iter().any(|l| l.s("from") == MONITOR) {
                        ui.label(RichText::new("monitor").strong().color(fmt::accent(ui)))
                            .on_hover_text(
                                "This monitor, to the servers that it reaches directly: latency \
                                 only, as the bandwidth is measured between the servers",
                            );
                        for to in &nodes {
                            match find(MONITOR, to) {
                                Some(l) if l.has("error") => {
                                    ui.label(
                                        RichText::new("failed").color(fmt::tone(ui, Tone::Bad)),
                                    )
                                    .on_hover_text(l.s("error"));
                                }
                                Some(l) if l.has("ping") => {
                                    let us = l["ping"].f("rtt_us_median");
                                    ui.label(
                                        RichText::new(latency(us))
                                            .strong()
                                            .color(levels[level(us)]),
                                    );
                                }
                                _ => {
                                    ui.label(quiet("–"));
                                }
                            }
                        }
                        ui.end_row();
                    }
                    for from in &nodes {
                        if nodes.len() < 2 {
                            break; // no link between servers
                        }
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
            ui.label(quiet(
                "Bandwidth not measured yet: Measure all links, above",
            ));
        }
    });
}

/// The measure of the links: what it does, how far it goes, and when it was last done.
fn measure_panel(app: &mut App, ui: &mut Ui, look: &Look) {
    let live = look.live().len();
    let status = look.get("status");
    let measuring = &status["measuring"];
    let links = look.list("links");
    let measured = links
        .iter()
        .filter(|l| l.s("from") != MONITOR)
        .filter(|l| l.has("ping") || l.has("probe"))
        .count();
    let from_monitor = links
        .iter()
        .filter(|l| l.s("from") == MONITOR && l.has("ping"))
        .count();
    let failed = links.iter().filter(|l| l.has("error")).count();
    let pairs = live * live.saturating_sub(1);
    super::style::card(ui).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(RichText::new("⏱").size(26.0).color(fmt::accent(ui)));
            ui.add_space(6.0);
            ui.vertical(|ui| {
                ui.label(RichText::new("Link measurements").font(super::style::title(14.5)));
                if !measuring.is_null() {
                    let (done, total) = (measuring.i("done"), measuring.i("total").max(1));
                    let mut text = format!("Measuring {done} of {total} links");
                    if let Some(link) = measuring["link"].as_array() {
                        text += &format!(": {}", fmt::strings(link).join(" → "));
                    }
                    ui.label(quiet(text));
                    ui.add(
                        egui::ProgressBar::new(done as f32 / total as f32)
                            .desired_width(ui.available_width().min(520.0))
                            .animate(true),
                    );
                } else if live == 0 {
                    ui.label(quiet("Needs a server up."));
                } else if measured == 0 && from_monitor == 0 {
                    ui.label(quiet(format!(
                        "Not measured yet: the latency from this monitor to each server, and the \
                         latency and bandwidth of the {pairs} links between the servers, which \
                         each server measures itself."
                    )));
                } else {
                    let when = app.measured.map_or(String::new(), |at| {
                        format!(", {} ago", fmt::duration(at.elapsed().as_secs_f64()))
                    });
                    let mut text = if pairs > 0 {
                        format!("{measured} of {pairs} links between the servers measured{when}")
                    } else {
                        format!("Measured{when}")
                    };
                    text += &format!(
                        "; latency from this monitor to {}.",
                        count(from_monitor, "server")
                    );
                    if failed > 0 {
                        text += &format!(" {} failed.", count(failed, "link"));
                    }
                    ui.label(quiet(text));
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if !measuring.is_null() {
                    ui.spinner();
                } else {
                    let text = if measured == 0 && from_monitor == 0 {
                        "⏱  Measure all links"
                    } else {
                        "⏱  Measure again"
                    };
                    let button = fmt::main_button(ui, text).min_size(Vec2::new(170.0, 32.0));
                    if ui
                        .add_enabled(live > 0, button)
                        .on_hover_text(
                            "The latency from this monitor to the servers, and the latency and \
                             bandwidth between them (m)",
                        )
                        .clicked()
                    {
                        app.acts.push(Act::Measure(Vec::new()));
                    }
                }
            });
        });
    });
    ui.add_space(12.0);
}

pub fn view(app: &mut App, ui: &mut Ui, look: &Look) {
    measure_panel(app, ui, look);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_columns_drop_the_start_that_the_names_share() {
        let names = |list: &[&str]| list.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        assert_eq!(
            shared_prefix(&names(&["broadwell-045", "broadwell-046"])),
            "broadwell-"
        );
        assert_eq!(shared_prefix(&names(&["node-a", "other-b"])), "");
        assert_eq!(shared_prefix(&names(&["a-1", "a-"])), "");
        assert_eq!(shared_prefix(&names(&["solo-1"])), "solo-");
    }
}
