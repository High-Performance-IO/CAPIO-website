//! The views of the monitor that list things: the overview, the apps, the files, the blocked apps,
//! the events and the console.

use std::collections::{BTreeMap, HashSet};

use eframe::egui::{self, RichText, Ui};
use serde_json::Value;

use super::charts::{self, Chart, Dash, Series};
use super::fmt::{
    self, Json, Tone, badge, bytes, clean, clock, count, duration, notice, panel, panel_with, path,
    quiet,
};
use super::table::{Key, Marks, Options, col, kept, table};
use super::{Act, App, Detail, Look, View, network, reply, traffic};

/// The icon, the word and the tone of each state of a server.
pub fn state_of(name: &str) -> (&'static str, &'static str, Tone) {
    match name {
        "up" => ("●", "up", Tone::Good),
        "partial" => ("◐", "partial", Tone::Warn),
        "control_off" => ("◐", "control off", Tone::Warn),
        "no_answer" => ("×", "no reply", Tone::Bad),
        "gone" => ("×", "gone", Tone::Bad),
        "offline" => ("○", "offline", Tone::Off),
        _ => ("○", "no server", Tone::Off),
    }
}

const STATE_ORDER: [&str; 7] = [
    "up",
    "partial",
    "control_off",
    "no_answer",
    "gone",
    "offline",
    "no_server",
];

/// The icon, the word, the tone and the group of each kind of event.
fn event_of(kind: &str) -> (&'static str, &'static str, Tone, &'static str) {
    match kind {
        "server_up" => ("▲", "server up", Tone::Good, "servers"),
        "server_down" => ("▼", "server down", Tone::Bad, "servers"),
        "connected" => ("+", "app connected", Tone::Good, "apps"),
        "left" => ("−", "app disconnected", Tone::Off, "apps"),
        "blocked" => ("◷", "blocked", Tone::Warn, "waits"),
        "unblocked" => ("▸", "unblocked", Tone::Good, "waits"),
        "committed" => ("✓", "committed", Tone::Good, "files"),
        "action" => ("»", "action", Tone::Off, "actions"),
        _ => ("!", "problem", Tone::Bad, "problems"),
    }
}

const EVENT_GROUPS: [&str; 6] = ["servers", "apps", "waits", "files", "actions", "problems"];

fn verdict_of(name: &str) -> (&'static str, &'static str, Tone) {
    match name {
        "deadlock" => ("×", "Deadlock", Tone::Bad),
        "no_producer" => ("!", "No writer", Tone::Warn),
        "running" => ("●", "Writer running", Tone::Good),
        _ => ("○", "Unknown cause", Tone::Off),
    }
}

const VERDICT_ORDER: [&str; 4] = ["deadlock", "no_producer", "running", "unknown"];

pub fn wait_key(w: &Value) -> String {
    format!("{}/{}", w.s("node"), w.i("id"))
}

fn index(list: &[&str], name: &str) -> f64 {
    list.iter().position(|n| *n == name).unwrap_or(list.len()) as f64
}

// ---- pieces

/// A server, which opens its details.
pub fn node_link(ui: &mut Ui, acts: &mut Vec<Act>, node: &str) {
    if ui.link(clean(node)).clicked() {
        acts.push(Act::Open(Detail::Server(node.to_string())));
    }
}

/// The interface that an app goes through, with the colour of its kind.
pub fn through(ui: &mut Ui, row: &Value) {
    let color = match row.s("variant") {
        "memory" => fmt::series(ui.visuals().dark_mode, "one"),
        "fs" => fmt::series(ui.visuals().dark_mode, "two"),
        _ => ui.visuals().weak_text_color(),
    };
    ui.label(RichText::new("●").color(color));
    ui.label(row.s("through"));
}

pub fn waited_text(ui: &mut Ui, look: &Look, w: &Value) {
    let seconds = look.waited(w);
    let mut text = RichText::new(duration(seconds)).strong();
    if seconds >= 60.0 {
        text = text.color(fmt::tone(ui, Tone::Bad));
    }
    ui.label(text);
}

pub fn verdict(ui: &mut Ui, w: &Value) {
    let cause = &w["cause"];
    let (icon, mut word, tone) = verdict_of(cause.s("verdict"));
    if cause.s("verdict") == "no_producer" && !cause.list("chain").is_empty() {
        word = "Writer blocked";
    }
    badge(ui, (icon, word, tone), None);
}

pub fn writer(w: &Value) -> String {
    match w["cause"].list("chain").first() {
        Some(first) => format!(
            "written by {} ({}) on {}",
            first.s("app"),
            first.i("tid"),
            first.s("node")
        ),
        None => String::new(),
    }
}

pub fn open_holders(w: &Value) -> Vec<&Value> {
    w.list("holders")
        .iter()
        .filter(|f| !f.b("committed"))
        .collect()
}

/// The buttons that end a wait.
pub fn wait_buttons(ui: &mut Ui, acts: &mut Vec<Act>, w: &Value) {
    if w.b("releasable") && ui.button("Release").on_hover_text(w.s("effect")).clicked() {
        acts.push(Act::Release(vec![(
            w.s("node").into(),
            w["id"].as_u64().unwrap_or_default(),
        )]));
    }
    let files: Vec<(String, String)> = open_holders(w)
        .iter()
        .map(|f| (f.s("node").to_string(), w.s("path").to_string()))
        .collect();
    if !files.is_empty()
        && ui
            .button("Commit file")
            .on_hover_text("Mark the file as complete")
            .clicked()
    {
        acts.push(Act::Commit(files));
    }
}

pub fn file_state(ui: &mut Ui, f: &Value) {
    let state = if f.b("committed") {
        ("●", "committed", Tone::Good)
    } else if f.b("directory") {
        ("▸", "directory", Tone::Off)
    } else {
        ("◌", "uncommitted", Tone::Warn)
    };
    badge(ui, state, None);
}

pub fn growth(ui: &mut Ui, look: &Look, f: &Value) {
    let writing = &f["writing"];
    if writing.is_null() {
        ui.label("–");
    } else if writing.f("per_second") > 0.0 {
        ui.label(format!("{}/s", bytes(writing.f("per_second"))));
    } else if look.now - writing.i("changed_ms") < 10_000 {
        ui.label("–"); // one refresh without growth says nothing
    } else {
        ui.label(quiet(format!(
            "idle {}",
            look.since(writing.i("changed_ms"))
        )));
    }
}

/// The filters of a list: words, and a server; then `more`.
fn filters(app: &mut App, ui: &mut Ui, look: &Look, more: impl FnOnce(&mut App, &mut Ui)) {
    ui.horizontal_wrapped(|ui| {
        let search = ui.add(
            egui::TextEdit::singleline(&mut app.filter)
                .hint_text("Filter ( / )")
                .desired_width(220.0),
        );
        if std::mem::take(&mut app.focus_filter) {
            search.request_focus();
        }
        if search.changed() {
            app.first_pages();
        }
        let mut nodes: Vec<String> = look
            .live()
            .iter()
            .map(|s| s.s("node").to_string())
            .collect();
        nodes.dedup();
        let before = app.server.clone();
        let shown = if app.server.is_empty() {
            "All servers".to_string()
        } else {
            app.server.clone()
        };
        egui::ComboBox::from_id_salt("server")
            .selected_text(shown)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut app.server, String::new(), "All servers");
                for node in nodes {
                    ui.selectable_value(&mut app.server, node.clone(), node);
                }
            });
        if app.server != before {
            app.first_pages();
        }
        more(app, ui);
    });
    ui.add_space(8.0);
}

// ---- the overview

/// What the servers cannot tell, because their CAPIO does not have the request.
fn missing_note(ui: &mut Ui, look: &Look) {
    let missing: HashSet<&str> = look
        .live()
        .iter()
        .flat_map(|s| fmt::strings(s.list("missing")))
        .collect();
    let names: Vec<&str> = [
        ("CLIENTS", "apps"),
        ("HISTORY", "past apps"),
        ("FILES", "files"),
        ("WAITERS", "blocked apps"),
        ("PING", "latency"),
    ]
    .into_iter()
    .filter(|(name, _)| missing.contains(name))
    .map(|(_, what)| what)
    .collect();
    if !names.is_empty() {
        notice(
            ui,
            Tone::Plain,
            &format!("This version of CAPIO does not tell: {}.", names.join(", ")),
        );
    }
}

fn health(app: &mut App, ui: &mut Ui, look: &Look) {
    let problems = look.list("health");
    if problems.is_empty() {
        egui::Frame::new()
            .fill(fmt::soft(ui, Tone::Good))
            .corner_radius(6.0)
            .inner_margin(10)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("✓ Healthy")
                            .strong()
                            .color(fmt::tone(ui, Tone::Good)),
                    );
                    ui.label(quiet("All servers up, no long waits."));
                });
            });
        return;
    }
    let bad = problems.iter().any(|p| p.s("level") == "bad");
    let of = if bad { Tone::Bad } else { Tone::Warn };
    egui::Frame::new()
        .fill(fmt::soft(ui, of))
        .corner_radius(6.0)
        .inner_margin(10)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let title = if bad {
                format!("× {}", count(problems.len(), "problem"))
            } else {
                format!("! {}", count(problems.len(), "warning"))
            };
            ui.label(RichText::new(title).strong().color(fmt::tone(ui, of)));
            let shown = if app.all_problems { 100 } else { 4 };
            for p in problems.iter().take(shown) {
                ui.horizontal_wrapped(|ui| {
                    let (sign, tone) = if p.s("level") == "bad" {
                        ("×", Tone::Bad)
                    } else {
                        ("!", Tone::Warn)
                    };
                    ui.label(RichText::new(sign).color(fmt::tone(ui, tone)));
                    if ui
                        .link(RichText::new(clean(p.s("text"))).strong())
                        .clicked()
                    {
                        app.acts.push(problem_place(p));
                    }
                    ui.label(quiet(clean(p.s("detail"))));
                });
            }
            if problems.len() > 4 {
                let text = if app.all_problems {
                    "Show less".to_string()
                } else {
                    format!("Show {} more", problems.len() - 4)
                };
                if ui.link(text).clicked() {
                    app.all_problems = !app.all_problems;
                }
            }
        });
}

/// Where the window shows more of a problem.
fn problem_place(p: &Value) -> Act {
    let key = &p["key"];
    let view = p.s("view");
    if key.is_null() || view == "overview" || view == "files" {
        return Act::Go(match view {
            "files" => View::Files,
            "blocked" => View::Blocked,
            "network" => View::Network,
            _ => View::Overview,
        });
    }
    let part = |i: usize| key[i].as_str().unwrap_or_default().to_string();
    match view {
        "server" => Act::Open(Detail::Server(key.as_str().unwrap_or_default().into())),
        "blocked" => Act::Open(Detail::Wait(part(0), key[1].as_u64().unwrap_or_default())),
        _ => Act::Open(Detail::Link(part(0), part(1))),
    }
}

fn tile(
    ui: &mut Ui,
    title: &str,
    value: String,
    note: String,
    series: Vec<(i64, f64)>,
    warn: bool,
) -> bool {
    super::style::card(ui)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(quiet(title));
                    let mut value = RichText::new(value).font(super::style::title(26.0));
                    if warn {
                        value = value.color(fmt::tone(ui, Tone::Warn));
                    }
                    ui.label(value);
                    ui.label(quiet(note));
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    charts::sparkline(ui, &series, fmt::accent(ui));
                });
            });
        })
        .response
        .interact(egui::Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

pub fn overview(app: &mut App, ui: &mut Ui, look: &Look) {
    let connecting_here = app.locate.phase != super::Phase::Idle && app.dialog.is_none();
    if look.list("servers").is_empty() || connecting_here {
        return nowhere(app, ui, look);
    }
    let points = look.list("points");
    let at = |p: &Value, i: usize| p[i].as_f64().unwrap_or_default();
    let line = |i: usize| -> Vec<(i64, f64)> {
        points.iter().map(|p| (at(p, 0) as i64, at(p, i))).collect()
    };
    let servers = look.list("servers");
    let expected = servers
        .iter()
        .filter(|s| s.has("info") || ["no_answer", "gone", "control_off"].contains(&s.s("state")))
        .count();
    let total = |what: &str| servers.iter().map(|s| s.i(what)).sum::<i64>();
    let blocked = look.list("blocked");
    let apps = look.list("apps").len();
    let stored = points.last().map_or(0.0, |p| at(p, 4));
    health(app, ui, look);
    missing_note(ui, look);
    ui.add_space(8.0);
    ui.columns(4, |columns| {
        let without = servers
            .iter()
            .filter(|s| ["offline", "no_server"].contains(&s.s("state")))
            .count();
        if tile(
            &mut columns[0],
            "Servers up",
            format!("{} of {expected}", look.live().len()),
            format!("{} without server", count(without, "machine")),
            line(1),
            false,
        ) {
            app.acts.push(Act::Go(View::Network));
        }
        let waiting: HashSet<String> = blocked
            .iter()
            .map(|w| format!("{}/{}", w.s("node"), w.i("tid")))
            .collect();
        if tile(
            &mut columns[1],
            "Connected apps",
            apps.to_string(),
            format!("{} running", apps.saturating_sub(waiting.len())),
            line(2),
            false,
        ) {
            app.acts.push(Act::Go(View::Apps));
        }
        let longest = blocked.first().map_or("none".to_string(), |w| {
            format!("longest {}", duration(look.waited(w)))
        });
        if tile(
            &mut columns[2],
            "Blocked apps",
            blocked.len().to_string(),
            longest,
            line(3),
            !blocked.is_empty(),
        ) {
            app.acts.push(Act::Go(View::Blocked));
        }
        let files = format!(
            "{}, {} uncommitted",
            count(total("files") as usize, "file"),
            total("uncommitted")
        );
        if tile(
            &mut columns[3],
            "In-memory data",
            bytes(stored),
            files,
            line(4),
            false,
        ) {
            app.acts.push(Act::Go(View::Files));
        }
    });
    ui.add_space(8.0);
    let wide = ui.available_width() > 1000.0;
    let left = |app: &mut App, ui: &mut Ui| {
        panel(ui, "Servers", |_| {}, |ui| server_table(app, ui, look));
        ui.add_space(8.0);
        let all = blocked.len();
        panel_with(
            ui,
            "Blocked apps",
            app,
            |ui, app| {
                if all > 5 && ui.link(format!("All {all}")).clicked() {
                    app.acts.push(Act::Go(View::Blocked));
                }
            },
            |ui, app| blocked_short(app, ui, look),
        );
        ui.add_space(8.0);
        panel(
            ui,
            "App activity",
            |_| {},
            |ui| {
                let dark = ui.visuals().dark_mode;
                let series =
                    [("connected", 2, "one"), ("blocked", 3, "two")].map(|(name, i, color)| {
                        Series {
                            name: name.into(),
                            color: fmt::series(dark, color),
                            dash: Dash::Solid,
                            points: points.iter().map(|p| [at(p, 0), at(p, i)]).collect(),
                        }
                    });
                charts::line_chart(
                    ui,
                    "apps",
                    &series,
                    |v| format!("{}", v.round()),
                    Chart::default(),
                );
            },
        );
    };
    let right = |app: &mut App, ui: &mut Ui| {
        panel_with(
            ui,
            "Network topology",
            app,
            |ui, app| {
                if ui.link("Open ›").clicked() {
                    app.acts.push(Act::Go(View::Network));
                }
            },
            |ui, app| network::map(app, ui, look, "small"),
        );
        ui.add_space(8.0);
        if traffic::has_traffic(look) {
            traffic::panel(app, ui, look, "overview");
        } else {
            panel(
                ui,
                "Server link speeds",
                |_| {},
                |ui| network::matrix(app, ui, look),
            );
        }
        ui.add_space(8.0);
        panel_with(
            ui,
            "Recent events",
            app,
            |ui, app| {
                if ui.link("All events").clicked() {
                    app.acts.push(Act::Go(View::Events));
                }
            },
            |ui, app| {
                let events: Vec<&Value> = look.list("events").iter().rev().take(10).collect();
                event_list(&mut app.acts, ui, &events);
            },
        );
    };
    if wide {
        ui.columns(2, |columns| {
            let [a, b] = columns else { unreachable!() };
            left(app, a);
            right(app, b);
        });
    } else {
        left(app, ui);
        ui.add_space(8.0);
        right(app, ui);
    }
}

fn server_table(app: &mut App, ui: &mut Ui, look: &Look) {
    let rows: Vec<&Value> = look.list("servers").iter().collect();
    let some = |ui: &mut Ui, row: &Value, text: String| {
        if row.has("info") {
            ui.label(text);
        } else {
            ui.label(quiet("–"));
        }
    };
    let cols = [
        col("node", "Server", |ui, r, acts| {
            node_link(ui, acts, r.s("node"))
        })
        .sort(|r| Key::T(r.s("node").into())),
        col("state", "State", |ui, r, _| {
            let since = r["since_ms"].as_i64().map(|ms| look.since(ms));
            badge(ui, state_of(r.s("state")), since);
            if r.has("info") && look.is_late(r.s("node")) {
                let late = format!("Last reply {} ago", look.since(r.i("answered_ms")));
                ui.label(RichText::new("●").color(fmt::tone(ui, Tone::Warn)))
                    .on_hover_text(late);
            }
        })
        .sort(|r| Key::N(index(&STATE_ORDER, r.s("state")))),
        col("apps", "Apps", move |ui, r, _| {
            some(ui, r, r.i("apps").to_string())
        })
        .sort(|r| Key::N(r["apps"].as_f64().unwrap_or(-1.0)))
        .number(),
        col("blocked", "Blocked", move |ui, r, _| {
            if r.has("info") && r.i("blocked") > 0 {
                ui.label(
                    RichText::new(r.i("blocked").to_string()).color(fmt::tone(ui, Tone::Warn)),
                );
            } else {
                some(ui, r, r.i("blocked").to_string());
            }
        })
        .sort(|r| Key::N(r["blocked"].as_f64().unwrap_or(-1.0)))
        .number(),
        col("files", "Files", move |ui, r, _| {
            some(ui, r, r.i("files").to_string())
        })
        .sort(|r| Key::N(r["files"].as_f64().unwrap_or(-1.0)))
        .number(),
        col("stored", "Memory", move |ui, r, _| {
            some(ui, r, bytes(r.f("stored")))
        })
        .sort(|r| Key::N(r["stored"].as_f64().unwrap_or(-1.0)))
        .number(),
        col("uptime", "Uptime", move |ui, r, _| {
            some(ui, r, duration(r["info"].f("uptime_s")))
        })
        .sort(|r| Key::N(r["info"]["uptime_s"].as_f64().unwrap_or(-1.0)))
        .number(),
    ];
    let faded = |r: &Value| ["offline", "no_server", "gone"].contains(&r.s("state"));
    let state = app.tables.entry("servers".into()).or_default();
    table(
        ui,
        "servers",
        state,
        &cols,
        &rows,
        &mut app.acts,
        Options {
            faded: Some(&faded),
            ..Default::default()
        },
    );
}

fn blocked_short(app: &mut App, ui: &mut Ui, look: &Look) {
    let rows = look.list("blocked");
    if rows.is_empty() {
        ui.label(quiet("No blocked apps."));
        return;
    }
    for (i, w) in rows.iter().take(5).enumerate() {
        if i > 0 {
            ui.separator();
        }
        ui.horizontal_wrapped(|ui| {
            if ui.link(RichText::new(clean(w.s("who"))).strong()).clicked() {
                app.acts.push(Act::Open(Detail::Wait(
                    w.s("node").into(),
                    w.i("id") as u64,
                )));
            }
            ui.label(quiet(format!("on {}, for", clean(w.s("node")))));
            waited_text(ui, look, w);
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(quiet(format!("{} waits for", w.s("request"))));
            let target = if w.s("path").is_empty() {
                w.s("name")
            } else {
                w.s("path")
            };
            path(ui, target);
            if !w.s("path").is_empty() {
                ui.label(quiet(w.s("reason")));
            }
        });
        ui.horizontal_wrapped(|ui| {
            verdict(ui, w);
            ui.label(quiet(writer(w)));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                wait_buttons(ui, &mut app.acts, w);
            });
        });
    }
}

/// The first page while no server answers: how far the node of the monitor is in the tailnet, or the
/// form that asks where the servers are.
fn nowhere(app: &mut App, ui: &mut Ui, look: &Look) {
    let status = look.get("status");
    let tailnet = &status["tailnet"];
    let unreachable = fmt::strings(status.list("unreachable"));
    ui.add_space(8.0);
    super::style::card(ui)
        .inner_margin(egui::Margin::same(24))
        .show(ui, |ui| {
            ui.set_max_width(680.0);
            if app.locate.phase != super::Phase::Idle && app.dialog.is_none() {
                if connecting(app, ui) {
                    app.locate.phase = super::Phase::Idle;
                }
                return;
            }
            ui.label(RichText::new("🖧").size(30.0).color(fmt::accent(ui)));
            ui.add_space(4.0);
            let errors = |ui: &mut Ui| {
                for line in &unreachable {
                    ui.label(format!("• {}", clean(line)));
                }
            };
            let again = |app: &mut App, ui: &mut Ui| {
                ui.add_space(8.0);
                if app.locate.asking {
                    locate_form(app, ui);
                } else if ui.button("Use another configuration").clicked() {
                    app.locate.asking = true;
                    app.locate.focus = true;
                    app.guess();
                }
            };
            match tailnet.s("state") {
                "login" => {
                    ui.heading("Add the monitor to the tailnet");
                    ui.label("The configuration has no key. Open this address and log in to add this machine:");
                    let url = tailnet.s("url").to_string();
                    if ui.link(&url).clicked() {
                        app.acts.push(Act::Browse(url));
                    }
                    again(app, ui);
                }
                "joining" => {
                    ui.heading("Joining the tailnet…");
                    again(app, ui);
                }
                "failed" => {
                    ui.heading("Cannot join the tailnet");
                    notice(ui, Tone::Bad, tailnet.s("error"));
                    ui.label("Retrying.");
                    again(app, ui);
                }
                _ if !tailnet.is_null() && status.b("nowhere") => {
                    ui.heading("Connected to the tailnet");
                    ui.label(format!(
                        "The monitor is in the tailnet as {}. No machine of the servers is online \
                         there yet: they show here as soon as one is.",
                        tailnet.s("name")
                    ));
                    errors(ui);
                    again(app, ui);
                }
                _ if !status.b("nowhere") => {
                    ui.heading("No reply from any server");
                    ui.label("Retrying. Errors:");
                    errors(ui);
                    again(app, ui);
                }
                _ => {
                    ui.heading("Connect to a workflow");
                    ui.label(quiet(
                        "Give the configuration file of its servers: the monitor finds them over MTCL or the tailnet that it names.",
                    ));
                    ui.add_space(8.0);
                    errors(ui);
                    app.guess();
                    locate_form(app, ui);
                }
            }
        });
    ui.add_space(20.0);
    ui.label(RichText::new("Or prepare one").font(super::style::title(14.5)));
    ui.add_space(6.0);
    ui.horizontal_top(|ui| {
        for (view, title, about) in [
            (
                View::CapioCl,
                "Write a CAPIO-CL file",
                "The files of the workflow, who writes and who reads them.",
            ),
            (
                View::Configuration,
                "Configure the servers",
                "capio.yaml: backend, discovery, storage and the control service.",
            ),
        ] {
            let clicked = super::style::card(ui)
                .show(ui, |ui| {
                    ui.set_width(300.0);
                    ui.set_min_height(70.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(view.icon()).size(20.0).color(fmt::accent(ui)));
                        ui.vertical(|ui| {
                            ui.label(RichText::new(title).font(super::style::title(13.5)));
                            ui.label(quiet(about));
                        });
                    });
                })
                .response
                .interact(egui::Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked();
            if clicked {
                app.acts.push(Act::Go(view));
            }
        }
    });
}

/// The form that asks for the configuration of the servers.
pub fn locate_form(app: &mut App, ui: &mut Ui) {
    ui.label(RichText::new("Workflow configuration").strong());
    let field = ui.add(
        egui::TextEdit::singleline(&mut app.locate.config)
            .hint_text("/path/to/capio.yaml")
            .desired_width(520.0),
    );
    if app.locate.focus {
        app.locate.focus = false;
        field.request_focus();
    }
    if field.changed() {
        app.locate.paths = crate::paths::complete(&app.locate.config).1;
        let directory = app
            .locate
            .config
            .rfind('/')
            .map_or("", |at| &app.locate.config[..=at])
            .to_string();
        for found in &mut app.locate.paths {
            *found = format!("{directory}{found}");
        }
        app.locate.paths.truncate(50);
    }
    if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
        app.connect();
    }
    if field.has_focus() && !app.locate.paths.is_empty() {
        let mut chosen = None;
        egui::ScrollArea::vertical()
            .max_height(140.0)
            .id_salt("paths")
            .show(ui, |ui| {
                for found in &app.locate.paths {
                    if ui
                        .selectable_label(false, RichText::new(found).monospace())
                        .clicked()
                    {
                        chosen = Some(found.clone());
                    }
                }
            });
        if let Some(chosen) = chosen {
            app.locate.config = chosen;
            app.locate.paths = crate::paths::complete(&app.locate.config).1;
        }
    }
    if !app.locate.error.is_empty() {
        notice(ui, Tone::Bad, &app.locate.error);
    }
    ui.horizontal(|ui| {
        let busy = app.locate.phase != super::Phase::Idle;
        if ui
            .add_enabled(!busy, fmt::main_button(ui, "Connect"))
            .clicked()
        {
            app.connect();
        }
        if ui
            .add_enabled(!busy, egui::Button::new("Browse…"))
            .clicked()
        {
            app.pick_config();
        }
    });
    ui.label(quiet(
        "The one that the servers run with. It tells how to find them, in their tailnet or with \
         MTCL. The servers of this machine need none.",
    ));
}

/// What libtailscale logged while the monitor joined the tailnet, the last line at the bottom.
fn tailnet_log(ui: &mut Ui, lines: &[String]) {
    ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
        ui.label(RichText::new("Tailscale log").small().strong());
        egui::Frame::new()
            .fill(super::style::of(ui).field)
            .stroke(egui::Stroke::new(1.0, super::style::of(ui).line))
            .corner_radius(6.0)
            .inner_margin(egui::Margin::same(8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width().min(640.0));
                egui::ScrollArea::vertical()
                    .id_salt("tailnet log")
                    .max_height(180.0)
                    .stick_to_bottom(true)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        if lines.is_empty() {
                            ui.label(quiet("Nothing yet."));
                        }
                        for line in lines {
                            ui.label(
                                RichText::new(clean(line)).font(egui::FontId::monospace(11.5)),
                            );
                        }
                    });
            });
    });
}

/// What a connection is doing, while the window waits for it; true if the user gives up on it.
pub fn connecting(app: &mut App, ui: &mut Ui) -> bool {
    let look = app.look();
    let status = look.get("status");
    let tailnet = &status["tailnet"];
    let state = tailnet.s("state");
    let shows_log = matches!(state, "login" | "joining" | "failed");
    if shows_log {
        app.locate.log = crate::native::tailnet_log();
    }
    let (step, about) = match (app.locate.phase, state) {
        (super::Phase::Reading, _) => ("Reading the configuration…", String::new()),
        (_, "login") => (
            "Log in to the tailnet",
            "The configuration has no key: open this address and log in, to add this machine to \
             the tailnet."
                .to_string(),
        ),
        (_, "joining") => ("Joining the tailnet…", String::new()),
        (_, "failed") => ("Joining the tailnet again…", String::new()),
        (super::Phase::Waiting(since), _) => (
            "Waiting for the servers…",
            match (status.b("nowhere"), tailnet.is_null()) {
                (true, false) => format!(
                    "In the tailnet as {}: no machine of the servers is online yet.",
                    tailnet.s("name")
                ),
                (true, true) => "No server has announced itself yet.".to_string(),
                _ => format!(
                    "Looking for {}.",
                    fmt::duration(since.elapsed().as_secs_f64())
                ),
            },
        ),
        (super::Phase::Idle, _) => ("", String::new()),
    };
    let mut cancel = false;
    ui.add_space(12.0);
    ui.vertical_centered(|ui| {
        ui.set_min_width(420.0);
        ui.add(egui::Spinner::new().size(36.0).color(fmt::accent(ui)));
        ui.add_space(12.0);
        ui.label(RichText::new(step).font(super::style::title(15.0)));
        ui.label(quiet(clean(&app.locate.config)));
        if !about.is_empty() {
            ui.label(quiet(about));
        }
        if state == "login" {
            let url = tailnet.s("url").to_string();
            if ui.link(&url).clicked() {
                app.acts.push(Act::Browse(url));
            }
        }
        ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
            if state == "failed" {
                notice(
                    ui,
                    Tone::Warn,
                    &format!("Cannot join the tailnet yet: {}", tailnet.s("error")),
                );
            }
            let unreachable = fmt::strings(status.list("unreachable"));
            if !shows_log && !unreachable.is_empty() {
                ui.add_space(8.0);
                ui.label(RichText::new("Not answering yet").small().strong());
                for line in unreachable.iter().take(8) {
                    ui.label(quiet(format!("• {}", clean(line))));
                }
            }
        });
        if shows_log {
            ui.add_space(10.0);
            tailnet_log(ui, &app.locate.log);
        }
        ui.add_space(14.0);
        cancel = ui
            .button("Cancel")
            .on_hover_text("Stop waiting: the monitor goes on looking for the servers")
            .clicked();
    });
    ui.add_space(4.0);
    cancel
}

// ---- the lists

pub fn apps(app: &mut App, ui: &mut Ui, look: &Look) {
    filters(app, ui, look, |app, ui| {
        ui.separator();
        if ui.selectable_label(!app.history, "Connected").clicked() {
            app.history = false;
            app.first_pages();
        }
        if ui.selectable_label(app.history, "History").clicked() {
            app.history = true;
            app.first_pages();
        }
    });
    if app.history {
        let history = look.get("history");
        let all = history.list("rows");
        let total = history.i("total") as usize;
        let rows = kept(all, &app.filter, &app.server, |r| {
            let state = if r.has("left_ms") {
                "disconnected"
            } else {
                "connected"
            };
            [
                r.s("node"),
                r.s("app"),
                r.s("through"),
                &r.i("pid").to_string(),
                &r.i("tid").to_string(),
                state,
            ]
            .map(String::from)
            .to_vec()
        });
        let title = format!("App history ({})", rows.len());
        let now = look.now;
        panel(
            ui,
            &title,
            |ui| {
                if all.len() < total {
                    ui.label(quiet(format!("last {} of {total}", all.len())));
                }
            },
            |ui| {
                let stayed = move |r: &Value| {
                    (r["left_ms"].as_i64().unwrap_or(now) - r.i("connected_ms")) as f64
                };
                let cols = [
                    col("app", "App", |ui, r, _| {
                        drop(ui.label(RichText::new(clean(r.s("app"))).strong()))
                    })
                    .sort(|r| Key::T(r.s("app").into())),
                    col("node", "Server", |ui, r, acts| {
                        node_link(ui, acts, r.s("node"))
                    })
                    .sort(|r| Key::T(r.s("node").into())),
                    col("through", "Interface", |ui, r, _| through(ui, r))
                        .sort(|r| Key::T(r.s("through").into())),
                    col("state", "State", |ui, r, _| {
                        let state = if r.has("left_ms") {
                            ("○", "disconnected", Tone::Off)
                        } else {
                            ("●", "connected", Tone::Good)
                        };
                        badge(ui, state, None);
                    })
                    .sort(|r| Key::N(f64::from(u8::from(r.has("left_ms"))))),
                    col("connected", "Connected", |ui, r, _| {
                        drop(ui.label(clock(r.i("connected_ms"))))
                    })
                    .sort(|r| Key::N(r.f("connected_ms"))),
                    col("left", "Disconnected", |ui, r, _| {
                        ui.label(r["left_ms"].as_i64().map_or("–".into(), clock));
                    })
                    .sort(|r| Key::N(r["left_ms"].as_f64().unwrap_or(f64::INFINITY))),
                    col("stayed", "Duration", move |ui, r, _| {
                        drop(ui.label(duration(stayed(r) / 1000.0)))
                    })
                    .sort(move |r| Key::N(stayed(r)))
                    .number(),
                    col("pid", "PID", |ui, r, _| {
                        drop(ui.label(r.i("pid").to_string()))
                    })
                    .sort(|r| Key::N(r.f("pid")))
                    .number(),
                    col("tid", "TID", |ui, r, _| {
                        drop(ui.label(r.i("tid").to_string()))
                    })
                    .sort(|r| Key::N(r.f("tid")))
                    .number(),
                ];
                let state = app.tables.entry("history".into()).or_default();
                table(
                    ui,
                    "history",
                    state,
                    &cols,
                    &rows,
                    &mut app.acts,
                    Options {
                        empty: "No match.",
                        ..Default::default()
                    },
                );
            },
        );
        return;
    }
    let wait = |r: &Value| -> Option<&Value> {
        let id = r["waiter"].as_u64()?;
        look.find_wait(r.s("node"), id)
    };
    let rows = kept(look.list("apps"), &app.filter, &app.server, |r| {
        let doing = wait(r).map_or("running".to_string(), |w| {
            format!("blocked {}", w.s("name"))
        });
        [
            r.s("node").to_string(),
            r.s("app").into(),
            r.s("through").into(),
            r.i("pid").to_string(),
            r.i("tid").to_string(),
            doing,
        ]
        .to_vec()
    });
    let empty = if look.list("apps").is_empty() {
        "No connected apps."
    } else {
        "No match."
    };
    panel(
        ui,
        &format!("Connected apps ({})", rows.len()),
        |_| {},
        |ui| {
            let cols = [
                col("app", "App", |ui, r, acts| {
                    if ui.link(RichText::new(clean(r.s("app"))).strong()).clicked() {
                        acts.push(Act::Open(Detail::App(r.s("node").into(), r.i("tid"))));
                    }
                })
                .sort(|r| Key::T(r.s("app").into())),
                col("node", "Server", |ui, r, acts| {
                    node_link(ui, acts, r.s("node"))
                })
                .sort(|r| Key::T(r.s("node").into())),
                col("through", "Interface", |ui, r, _| through(ui, r))
                    .sort(|r| Key::T(r.s("through").into())),
                col("state", "State", |ui, r, _| match wait(r) {
                    Some(w) => {
                        let seconds = look.waited(w);
                        let tone = if seconds >= 60.0 {
                            Tone::Bad
                        } else {
                            Tone::Warn
                        };
                        badge(ui, ("◷", "blocked", tone), Some(duration(seconds)));
                    }
                    None => badge(ui, ("●", "running", Tone::Good), None),
                })
                .sort(|r| Key::N(wait(r).map_or(1.0, |w| -w.f("seconds")))),
                col("doing", "Activity", |ui, r, _| {
                    if let Some(w) = wait(r) {
                        ui.label(w.s("request"));
                        path(ui, w.s("path"));
                    } else if let Some(last) = r.list("writes").last().and_then(Value::as_str) {
                        ui.label("writes");
                        path(ui, last);
                    } else {
                        ui.label("–");
                    }
                }),
                col("writes", "Writes", |ui, r, _| {
                    drop(ui.label(count(r.list("writes").len(), "file")))
                })
                .sort(|r| Key::N(r.list("writes").len() as f64))
                .number(),
                col("since", "Duration", |ui, r, _| {
                    ui.label(
                        r["connected_ms"]
                            .as_i64()
                            .map_or("–".into(), |ms| look.since(ms)),
                    );
                })
                .sort(|r| Key::N(-r.f("connected_ms")))
                .number(),
                col("pid", "PID", |ui, r, _| {
                    drop(ui.label(r.i("pid").to_string()))
                })
                .sort(|r| Key::N(r.f("pid")))
                .number(),
            ];
            let state = app.tables.entry("apps".into()).or_default();
            table(
                ui,
                "apps",
                state,
                &cols,
                &rows,
                &mut app.acts,
                Options {
                    empty,
                    ..Default::default()
                },
            );
        },
    );
}

pub fn files(app: &mut App, ui: &mut Ui, look: &Look) {
    let grouped = app.files.grouped;
    // the files are many: the dashboard searches and sorts them, and gives the page that shows
    let state = app.tables.entry("files".into()).or_default().clone();
    let query = crate::files::Query {
        text: app.filter.clone(),
        node: app.server.clone(),
        within: if grouped {
            None
        } else {
            app.files.within.clone()
        },
        uncommitted: app.unfinished,
        grouped,
        sort: state.sort.unwrap_or("path").to_string(),
        down: state.down,
        page: state.page,
        size: state.size,
    };
    let blocked: Vec<&str> = look.list("blocked").iter().map(|w| w.s("path")).collect();
    let asked = format!("{query:?}{}{blocked:?}", look.get("files")["read"]);
    if asked != app.files.asked {
        let data = app.dash.files(&query);
        app.table("files").page = data["page"].as_u64().unwrap_or(1) as usize;
        app.files.asked = asked;
        app.files.data = Some(data);
    }
    filters(app, ui, look, |app, ui| {
        ui.separator();
        if ui.selectable_label(!app.files.grouped, "Files").clicked() {
            app.acts.push(Act::Files {
                grouped: false,
                within: None,
            });
        }
        if ui
            .selectable_label(app.files.grouped, "Directories")
            .clicked()
        {
            app.acts.push(Act::Files {
                grouped: true,
                within: None,
            });
        }
        if ui
            .checkbox(&mut app.unfinished, "Uncommitted only")
            .changed()
        {
            app.first_pages();
        }
    });
    for t in look.get("files").list("truncated") {
        notice(
            ui,
            Tone::Warn,
            &format!(
                "{} lists its first {} files only: a CAPIO server does not list more.",
                t.s("node"),
                fmt::thousands(t.i("listed") as u64)
            ),
        );
    }
    let data = app.files.data.clone().unwrap_or_default();
    let total = data.i("total") as usize;
    let rows: Vec<&Value> = data.list("rows").iter().collect();
    let any = look.list("servers").iter().any(|s| s.i("files") > 0);
    let empty = if any { "No match." } else { "No files." };
    let title = format!(
        "{} ({})",
        if grouped { "Directories" } else { "Files" },
        fmt::thousands(total as u64)
    );
    let within = app.files.within.clone();
    panel_with(
        ui,
        &title,
        app,
        |ui, app| {
            if let Some(within) = within.filter(|_| !grouped) {
                if ui
                    .small_button("×")
                    .on_hover_text("Show every directory")
                    .clicked()
                {
                    app.acts.push(Act::Files {
                        grouped: false,
                        within: None,
                    });
                }
                path(ui, &within);
                ui.label("in");
            }
        },
        |ui, app| {
            let waits = |ui: &mut Ui, r: &Value| {
                if r.i("waits") > 0 {
                    ui.label(
                        RichText::new(count(r.i("waits") as usize, "app"))
                            .color(fmt::tone(ui, Tone::Warn)),
                    );
                } else {
                    ui.label("–");
                }
            };
            let state = app.tables.entry("files".into()).or_default();
            let options = Options {
                empty,
                paged: Some(total),
                ..Default::default()
            };
            if grouped {
                let cols = [
                    col("path", "Directory", |ui, r, acts| {
                        if path(ui, r.s("path"))
                            .interact(egui::Sense::click())
                            .clicked()
                        {
                            acts.push(Act::Files {
                                grouped: false,
                                within: Some(r.s("path").into()),
                            });
                        }
                    })
                    .sorted_elsewhere(),
                    col("node", "Servers", |ui, r, acts| {
                        let nodes = fmt::strings(r.list("nodes"));
                        if let [one] = nodes.as_slice() {
                            node_link(ui, acts, one);
                        } else {
                            ui.label(count(nodes.len(), "server"))
                                .on_hover_text(nodes.join(", "));
                        }
                    })
                    .sorted_elsewhere(),
                    col("files", "Files", |ui, r, _| {
                        drop(ui.label(fmt::thousands(r.i("files") as u64)))
                    })
                    .sorted_elsewhere()
                    .number(),
                    col("uncommitted", "Uncommitted", |ui, r, _| {
                        drop(ui.label(r.i("uncommitted").to_string()))
                    })
                    .sorted_elsewhere()
                    .number(),
                    col("size", "Size", |ui, r, _| {
                        drop(ui.label(bytes(r.f("size"))))
                    })
                    .sorted_elsewhere()
                    .number(),
                    col("waits", "Waiters", move |ui, r, _| waits(ui, r))
                        .sorted_elsewhere()
                        .number(),
                ];
                table(ui, "files", state, &cols, &rows, &mut app.acts, options);
            } else {
                let cols = [
                    col("path", "Path", |ui, r, acts| {
                        if path(ui, r.s("path"))
                            .interact(egui::Sense::click())
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            acts.push(Act::Open(Detail::File(
                                r.s("node").into(),
                                r.b("memory"),
                                r.s("path").into(),
                            )));
                        }
                    })
                    .sorted_elsewhere(),
                    col("node", "Server", |ui, r, acts| {
                        node_link(ui, acts, r.s("node"))
                    })
                    .sorted_elsewhere(),
                    col("state", "State", |ui, r, _| file_state(ui, r)).sorted_elsewhere(),
                    col("size", "Size", |ui, r, _| {
                        drop(ui.label(bytes(r.f("size"))))
                    })
                    .sorted_elsewhere()
                    .number(),
                    col("growth", "Write rate", |ui, r, _| growth(ui, look, r))
                        .sorted_elsewhere()
                        .number(),
                    col("open", "Open by", |ui, r, _| {
                        let tids: HashSet<i64> =
                            r.list("open").iter().map(|o| o.i("tid")).collect();
                        ui.label(count(tids.len(), "app"));
                    })
                    .sorted_elsewhere()
                    .number(),
                    col("waits", "Waiters", move |ui, r, _| waits(ui, r))
                        .sorted_elsewhere()
                        .number(),
                    col("held", "Storage", |ui, r, _| {
                        drop(ui.label(if r.b("memory") { "memory" } else { "disk" }))
                    })
                    .sorted_elsewhere(),
                    col("view", "", |ui, r, acts| {
                        if !r.b("directory") && ui.small_button("View").clicked() {
                            acts.push(Act::Content(r.s("node").into(), r.s("path").into()));
                        }
                    }),
                ];
                table(ui, "files", state, &cols, &rows, &mut app.acts, options);
            }
        },
    );
}

pub fn blocked(app: &mut App, ui: &mut Ui, look: &Look) {
    let rows = kept(look.list("blocked"), &app.filter, &app.server, |w| {
        let verdict = verdict_of(w["cause"].s("verdict")).1;
        [w.s("node"), w.s("who"), w.s("name"), verdict]
            .map(String::from)
            .to_vec()
    });
    let marked: Vec<&Value> = rows
        .iter()
        .copied()
        .filter(|w| app.marked.contains(&wait_key(w)))
        .collect();
    let free: Vec<(String, u64)> = marked
        .iter()
        .filter(|w| w.b("releasable"))
        .map(|w| {
            (
                w.s("node").to_string(),
                w["id"].as_u64().unwrap_or_default(),
            )
        })
        .collect();
    let mut files: BTreeMap<(String, String), ()> = BTreeMap::new();
    for w in &marked {
        for f in open_holders(w) {
            files.insert((f.s("node").to_string(), w.s("path").to_string()), ());
        }
    }
    let files: Vec<(String, String)> = files.into_keys().collect();
    let count_marked = marked.len();
    filters(app, ui, look, |app, ui| {
        if count_marked > 0 {
            let text = if count_marked == free.len() {
                format!("Release {} selected", free.len())
            } else {
                format!("Release {} of {count_marked} selected", free.len())
            };
            if ui
                .add_enabled(!free.is_empty(), fmt::danger(&text))
                .clicked()
            {
                app.acts.push(Act::Release(free.clone()));
            }
            if !files.is_empty()
                && ui
                    .add(fmt::danger(&format!(
                        "Commit {}",
                        count(files.len(), "file")
                    )))
                    .clicked()
            {
                app.acts.push(Act::Commit(files.clone()));
            }
        }
    });
    let empty = if look.list("blocked").is_empty() {
        "No blocked apps."
    } else {
        "No match."
    };
    panel(
        ui,
        &format!("Blocked apps ({})", rows.len()),
        |_| {},
        |ui| {
            let cols = [
                col("waited", "Blocked for", |ui, w, _| waited_text(ui, look, w))
                    .sort(|w| Key::N(w.f("seconds")))
                    .number(),
                col("who", "App", |ui, w, acts| {
                    if ui.link(clean(w.s("who"))).clicked() {
                        acts.push(Act::Open(Detail::Wait(
                            w.s("node").into(),
                            w.i("id") as u64,
                        )));
                    }
                })
                .sort(|w| Key::T(w.s("who").into())),
                col("path", "Waiting for", |ui, w, _| {
                    ui.label(format!("{} of", w.s("request")));
                    let target = if w.s("path").is_empty() {
                        w.s("name")
                    } else {
                        w.s("path")
                    };
                    path(ui, target);
                    if !w.s("path").is_empty() {
                        ui.label(quiet(w.s("reason")));
                    }
                })
                .sort(|w| {
                    Key::T(
                        if w.s("path").is_empty() {
                            w.s("name")
                        } else {
                            w.s("path")
                        }
                        .into(),
                    )
                }),
                col("cause", "Cause", |ui, w, _| {
                    ui.vertical(|ui| {
                        verdict(ui, w);
                        let by = writer(w);
                        if !by.is_empty() {
                            ui.label(quiet(by));
                        }
                    });
                })
                .sort(|w| Key::N(index(&VERDICT_ORDER, w["cause"].s("verdict")))),
                col("node", "Server", |ui, w, acts| {
                    node_link(ui, acts, w.s("node"))
                })
                .sort(|w| Key::T(w.s("node").into())),
                col("actions", "", |ui, w, acts| wait_buttons(ui, acts, w)),
            ];
            let state = app.tables.entry("blocked".into()).or_default();
            let key = |w: &Value| wait_key(w);
            table(
                ui,
                "blocked",
                state,
                &cols,
                &rows,
                &mut app.acts,
                Options {
                    empty,
                    marks: Some(Marks {
                        marked: &mut app.marked,
                        key: &key,
                    }),
                    ..Default::default()
                },
            );
        },
    );
}

fn event_row(ui: &mut Ui, acts: &mut Vec<Act>, e: &Value) {
    ui.label(quiet(clock(e.i("ms"))));
    let (icon, word, tone, _) = event_of(e.s("kind"));
    badge(ui, (icon, word, tone), None);
    if e.s("node").is_empty() {
        ui.label("");
    } else {
        node_link(ui, acts, e.s("node"));
    }
    ui.label(clean(e.s("text")));
    ui.end_row();
}

fn event_list(acts: &mut Vec<Act>, ui: &mut Ui, events: &[&Value]) {
    if events.is_empty() {
        ui.label(quiet("No events yet."));
        return;
    }
    egui::Grid::new(ui.next_auto_id())
        .spacing([14.0, 4.0])
        .show(ui, |ui| {
            for e in events {
                event_row(ui, acts, e);
            }
        });
}

pub fn events(app: &mut App, ui: &mut Ui, look: &Look) {
    let group = app.event_group;
    let mut rows = kept(look.list("events"), &app.filter, &app.server, |e| {
        [e.s("node"), e.s("text"), event_of(e.s("kind")).1]
            .map(String::from)
            .to_vec()
    });
    rows.retain(|e| group.is_empty() || event_of(e.s("kind")).3 == group);
    rows.reverse();
    filters(app, ui, look, |app, ui| {
        ui.separator();
        for g in std::iter::once("").chain(EVENT_GROUPS) {
            if ui
                .selectable_label(app.event_group == g, if g.is_empty() { "all" } else { g })
                .clicked()
            {
                app.event_group = g;
                app.first_pages();
            }
        }
    });
    panel(
        ui,
        &format!("Events ({})", rows.len()),
        |ui| drop(ui.label(quiet("last 1000"))),
        |ui| {
            let cols = [
                col("ms", "Time", |ui, e, _| {
                    drop(ui.label(quiet(clock(e.i("ms")))))
                }),
                col("kind", "Event", |ui, e, _| {
                    let (icon, word, tone, _) = event_of(e.s("kind"));
                    badge(ui, (icon, word, tone), None);
                }),
                col("node", "Server", |ui, e, acts| {
                    if !e.s("node").is_empty() {
                        node_link(ui, acts, e.s("node"));
                    }
                }),
                col("text", "", |ui, e, _| drop(ui.label(clean(e.s("text"))))),
            ];
            let state = app.tables.entry("events".into()).or_default();
            table(
                ui,
                "events",
                state,
                &cols,
                &rows,
                &mut app.acts,
                Options {
                    empty: "No events yet.",
                    ..Default::default()
                },
            );
        },
    );
}

// ---- the console

fn argument_hint(request: &str) -> (&'static str, &'static str) {
    match request {
        "PING" => ("node2 10", "target server, round trips"),
        "PROBE" => ("node2 8388608", "target server, bytes"),
        "FILES" => ("/data", "path prefix (optional)"),
        "COMMIT" => ("/data/file", "file path"),
        "RELEASE" => ("12", "waiter id, from WAITERS"),
        "READ" => ("0 4096 /data/file", "offset, length, path"),
        _ => ("", "No arguments"),
    }
}

pub fn console(app: &mut App, ui: &mut Ui, look: &Look) {
    let live: Vec<String> = look
        .live()
        .iter()
        .map(|s| s.s("node").to_string())
        .collect();
    if !live.contains(&app.console.node) {
        app.console.node = live.first().cloned().unwrap_or_default();
    }
    let requests = crate::dashboard::requests();
    let mut send = false;
    panel(
        ui,
        "Server request",
        |_| {},
        |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label("Server");
                egui::ComboBox::from_id_salt("console node")
                    .selected_text(app.console.node.clone())
                    .show_ui(ui, |ui| {
                        for node in &live {
                            ui.selectable_value(&mut app.console.node, node.clone(), node);
                        }
                    });
                ui.label("Request");
                egui::ComboBox::from_id_salt("console request")
                    .selected_text(app.console.request.clone())
                    .show_ui(ui, |ui| {
                        for (name, changes) in requests.iter().filter(|(name, _)| *name != "HELLO")
                        {
                            let label = if *changes {
                                format!("{name} (modifies)")
                            } else {
                                name.to_string()
                            };
                            ui.selectable_value(&mut app.console.request, name.to_string(), label);
                        }
                    });
                ui.label("Arguments");
                let (example, _) = argument_hint(&app.console.request);
                let field = ui.add(
                    egui::TextEdit::singleline(&mut app.console.args)
                        .hint_text(example)
                        .desired_width(260.0),
                );
                if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    send = true;
                }
                let busy = app.console.busy;
                let text = if busy { "Sending…" } else { "Send" };
                if ui
                    .add_enabled(
                        !busy && !app.console.node.is_empty(),
                        fmt::main_button(ui, text),
                    )
                    .clicked()
                {
                    send = true;
                }
            });
            ui.label(quiet(argument_hint(&app.console.request).1));
        },
    );
    if send && !app.console.busy && !app.console.node.is_empty() {
        let c = &app.console;
        let (node, request, args) = (c.node.clone(), c.request.clone(), c.args.trim().to_string());
        let changes = requests
            .iter()
            .any(|(name, changes)| *name == request && *changes);
        if changes {
            app.dialog = Some(super::Dialog::Confirm {
                title: format!("Run {request}?"),
                items: vec![format!("{node} {request} {args}").trim().to_string()],
                text: "It modifies the server.".into(),
                action: "Run".into(),
                then: super::Pending::Console(node, request, args),
            });
        } else {
            app.send_request(node, request, args, false);
        }
    }
    if app.console.log.is_empty() {
        return;
    }
    ui.add_space(8.0);
    let mut clear = false;
    panel(
        ui,
        "Replies",
        |ui| clear = ui.button("Clear").clicked(),
        |ui| {
            for entry in &mut app.console.log {
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label(RichText::new(clean(&entry.asked)).monospace().strong());
                    ui.label(quiet(format!("{}, {} ms", clock(entry.ms), entry.took)));
                    let structured =
                        matches!(&entry.result, Some(Ok(data)) if reply::structured(data));
                    if structured {
                        let text = if entry.raw { "Table" } else { "Raw JSON" };
                        if ui.small_button(text).clicked() {
                            entry.raw = !entry.raw;
                        }
                    }
                });
                match &entry.result {
                    None => drop(ui.spinner()),
                    Some(Err(error)) => drop(
                        ui.label(
                            RichText::new(clean(error))
                                .color(fmt::tone(ui, Tone::Bad))
                                .monospace(),
                        ),
                    ),
                    Some(Ok(data)) => reply::show(ui, entry.id, data, entry.raw),
                }
            }
        },
    );
    if clear {
        app.console.log.clear();
    }
}
