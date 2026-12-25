//! The details of what was clicked, beside the view: a server, an app, a file, a wait or a link.

use eframe::egui::{self, RichText, Ui};
use serde_json::Value;

use super::charts::{self, Chart, Dash, Series};
use super::fmt::{
    self, Json, Tone, badge, bytes, clean, clock, count, duration, field, notice, path, quiet,
};
use super::monitor::{
    file_state, growth, node_link, open_holders, through, wait_buttons, waited_text,
};
use super::network::{link, rates, tailnet_path};
use super::{Act, App, Detail, Look, View, tailnet};

fn heading(ui: &mut Ui, text: &str) {
    ui.add_space(8.0);
    ui.label(RichText::new(text).strong().size(15.0));
}

/// The title and the content of the drawer; a note when what it was about is not there any more.
pub fn drawer(app: &mut App, ui: &mut Ui, look: &Look) {
    let Some(detail) = app.detail.clone() else {
        return;
    };
    let mut acts = Vec::new();
    ui.horizontal(|ui| {
        let title = match &detail {
            Detail::Server(node) => node.clone(),
            Detail::App(node, tid) => look
                .find_app(node, *tid)
                .map_or("Not found".into(), |a| a.s("app").to_string()),
            Detail::File(_, _, name) => {
                let cut = name.trim_end_matches('/').rfind('/').map_or(0, |at| at + 1);
                if name[cut..].is_empty() {
                    name.clone()
                } else {
                    name[cut..].to_string()
                }
            }
            Detail::Wait(node, id) => look
                .find_wait(node, *id)
                .map_or("Not found".into(), |w| w.s("who").to_string()),
            Detail::Link(a, b) => format!("{a} – {b}"),
            Detail::Machine(_) => "Machine".into(),
        };
        ui.heading(clean(&title));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("×").on_hover_text("Close details").clicked() {
                acts.push(Act::CloseDetail);
            }
        });
    });
    ui.separator();
    let found = match &detail {
        Detail::Server(node) => server(ui, &mut acts, look, node),
        Detail::App(node, tid) => app_detail(ui, &mut acts, look, node, *tid),
        Detail::Wait(node, id) => match look.find_wait(node, *id) {
            Some(w) => {
                why(ui, &mut acts, look, w);
                if look.find_app(node, w.i("tid")).is_some() && ui.link("App details").clicked() {
                    acts.push(Act::Open(Detail::App(node.clone(), w.i("tid"))));
                }
                true
            }
            None => false,
        },
        Detail::File(node, memory, name) => file(app, ui, &mut acts, look, node, *memory, name),
        Detail::Link(a, b) => link_detail(ui, &mut acts, look, a, b),
        Detail::Machine(id) => tailnet::machine(app, ui, &mut acts, look, *id),
    };
    if !found {
        ui.label(match &detail {
            Detail::App(..) => "The app disconnected.",
            Detail::Wait(..) => "The app is no longer blocked.",
            Detail::File(..) => "No server holds this file.",
            Detail::Machine(_) => "The machine is not in the tailnet.",
            _ => "The server is no longer listed.",
        });
    }
    app.acts.extend(acts);
}

fn server(ui: &mut Ui, acts: &mut Vec<Act>, look: &Look, node: &str) -> bool {
    let Some(s) = look
        .list("servers")
        .iter()
        .find(|row| row.s("node") == node)
    else {
        return false;
    };
    let (m, i) = (&s["machine"], &s["info"]);
    badge(
        ui,
        super::monitor::state_of(s.s("state")),
        s["since_ms"].as_i64().map(|ms| look.since(ms)),
    );
    let advice = match s.s("state") {
        "control_off" => {
            "Control service off. Restart the server with -o capio.control.enabled=true."
        }
        "no_server" => "In the tailnet, but not running a known CAPIO server.",
        "offline" => "Not connected to the tailnet.",
        "gone" => "No server lists it: it ended, or its network is down.",
        _ => "",
    };
    if !advice.is_empty() {
        ui.label(advice);
    }
    if s.has("error") && s.s("state") != "control_off" {
        notice(ui, Tone::Bad, s.s("error"));
    }
    if s.has("network_error") {
        notice(ui, Tone::Warn, s.s("network_error"));
    }
    if !i.is_null() {
        ui.horizontal(|ui| {
            if ui.button("Configuration").clicked() {
                acts.push(Act::Config(node.into()));
            }
            if ui.button("Apps").clicked() {
                acts.push(Act::GoServer(View::Apps, node.into()));
            }
            if ui.button("Files").clicked() {
                acts.push(Act::GoServer(View::Files, node.into()));
            }
        });
    }
    egui::Grid::new("server detail")
        .num_columns(2)
        .spacing([12.0, 4.0])
        .show(ui, |ui| {
            if !i.is_null() {
                field(ui, "Workflow", |ui| drop(ui.label(clean(i.s("workflow")))));
                field(ui, "Backend", |ui| {
                    drop(ui.label(format!(
                        "{}, {} discovery",
                        i.s("backend"),
                        i.s("discovery")
                    )))
                });
                if !i.s("root").is_empty() {
                    field(ui, "Root directory", |ui| drop(path(ui, i.s("root"))));
                }
                field(ui, "Process", |ui| {
                    drop(ui.label(format!("pid {}, CAPIO {}", i.i("pid"), i.s("version"))))
                });
                field(ui, "Uptime", |ui| drop(ui.label(duration(i.f("uptime_s")))));
                field(ui, "Data", |ui| {
                    ui.label(format!(
                        "{}, {} in memory",
                        count(s.i("files") as usize, "file"),
                        bytes(s.f("stored"))
                    ));
                });
            }
            if !s.s("via").is_empty() {
                let text = if s.b("direct") {
                    format!("direct, {}", s.s("via"))
                } else {
                    format!(
                        "via {}",
                        if s.s("relay").is_empty() {
                            s.s("via")
                        } else {
                            s.s("relay")
                        }
                    )
                };
                field(ui, "Connection", |ui| drop(ui.label(text)));
            }
            if let Some(answered) = s["answered_ms"].as_i64() {
                let text = if i.is_null() {
                    clock(answered)
                } else {
                    format!("{} ago", look.since(answered))
                };
                field(ui, "Last reply", |ui| drop(ui.label(text)));
            }
            if !i.is_null()
                && let Some(listed) = s["listed_ms"].as_i64()
            {
                field(ui, "File list", |ui| {
                    drop(ui.label(format!("read {} ago", look.since(listed))))
                });
            }
            if !m.is_null() {
                let host = m.s("host");
                let as_host = if !host.is_empty() && host != node {
                    format!(", as {host}")
                } else {
                    String::new()
                };
                let online = if m.b("online") { "online" } else { "offline" };
                field(ui, "Tailnet", |ui| {
                    drop(ui.label(format!("{online}{as_host}")))
                });
                if !m.b("online")
                    && let Some(seen) = fmt::parse_time(m.s("last_seen"))
                {
                    field(ui, "Last seen", |ui| {
                        drop(ui.label(format!("{}, {} ago", clock(seen), look.since(seen))))
                    });
                }
                let addresses = fmt::strings(m.list("addresses"));
                if !addresses.is_empty() {
                    field(ui, "Addresses", |ui| drop(ui.label(addresses.join(" "))));
                }
                let tags = fmt::strings(m.list("tags"));
                if !tags.is_empty() {
                    field(ui, "Tags", |ui| drop(ui.label(tags.join(" "))));
                }
            }
        });
    let others: Vec<&Value> = look
        .live()
        .into_iter()
        .filter(|o| o.s("node") != node && !i.is_null())
        .collect();
    if !others.is_empty() {
        heading(ui, "Links");
        for o in others {
            let l = link(look, node, o.s("node"));
            let mut parts = Vec::new();
            if l.apart {
                parts.push("not connected".to_string());
            }
            parts.extend(l.us.map(fmt::latency));
            if !l.rates.is_empty() {
                parts.push(rates(&l.rates));
            }
            parts.extend(l.tailnet.map(tailnet_path));
            ui.horizontal_wrapped(|ui| {
                if ui.link(clean(o.s("node"))).clicked() {
                    acts.push(Act::Open(Detail::Link(node.into(), o.s("node").into())));
                }
                ui.label(quiet(if parts.is_empty() {
                    "not measured".to_string()
                } else {
                    parts.join(", ")
                }));
            });
        }
    }
    let apps: Vec<&Value> = look
        .list("apps")
        .iter()
        .filter(|a| a.s("node") == node)
        .collect();
    if !apps.is_empty() {
        heading(ui, "Apps");
        for a in apps {
            ui.horizontal_wrapped(|ui| {
                if ui.link(clean(a.s("app"))).clicked() {
                    acts.push(Act::Open(Detail::App(node.into(), a.i("tid"))));
                }
                through(ui, a);
                app_state(ui, look, a);
            });
        }
    }
    true
}

fn wait_of<'a>(look: &'a Look, a: &Value) -> Option<&'a Value> {
    look.find_wait(a.s("node"), a["waiter"].as_u64()?)
}

fn app_state(ui: &mut Ui, look: &Look, a: &Value) {
    match wait_of(look, a) {
        Some(w) => badge(
            ui,
            ("◷", "blocked", Tone::Warn),
            Some(duration(look.waited(w))),
        ),
        None => badge(ui, ("●", "running", Tone::Good), None),
    }
}

fn app_detail(ui: &mut Ui, acts: &mut Vec<Act>, look: &Look, node: &str, tid: i64) -> bool {
    let Some(a) = look.find_app(node, tid) else {
        return false;
    };
    app_state(ui, look, a);
    egui::Grid::new("app detail")
        .num_columns(2)
        .spacing([12.0, 4.0])
        .show(ui, |ui| {
            field(ui, "Server", |ui| node_link(ui, acts, node));
            field(ui, "Interface", |ui| through(ui, a));
            field(ui, "Process", |ui| {
                drop(ui.label(format!("pid {}, thread {tid}", a.i("pid"))))
            });
            if let Some(connected) = a["connected_ms"].as_i64() {
                field(ui, "Connected", |ui| {
                    drop(ui.label(format!(
                        "{}, {} ago",
                        clock(connected),
                        look.since(connected)
                    )))
                });
            }
        });
    if let Some(w) = wait_of(look, a) {
        why(ui, acts, look, w);
    }
    let writes = fmt::strings(a.list("writes"));
    heading(
        ui,
        &if writes.is_empty() {
            "No files written".to_string()
        } else {
            format!("Files written ({})", writes.len())
        },
    );
    for p in writes.iter().take(200) {
        path(ui, p);
    }
    true
}

/// Why an app waits, step by step, and what can be done.
fn why(ui: &mut Ui, acts: &mut Vec<Act>, look: &Look, w: &Value) {
    let cause = &w["cause"];
    let verdict = cause.s("verdict");
    let chain = cause.list("chain");
    heading(ui, "Cause");
    ui.horizontal(|ui| {
        ui.label("Blocked for");
        waited_text(ui, look, w);
    });
    let target = if w.s("path").is_empty() {
        w.s("name")
    } else {
        w.s("path")
    };
    ui.horizontal_wrapped(|ui| {
        ui.label("1.");
        ui.label(RichText::new(clean(w.s("who"))).strong());
        ui.label(format!(
            "on {} waits in {} for",
            w.s("node"),
            w.s("request")
        ));
        path(ui, target);
        if !w.s("path").is_empty() {
            ui.label(w.s("reason"));
        }
    });
    for (i, p) in chain.iter().enumerate() {
        let again = p.s("node") == w.s("node") && p.i("tid") == w.i("tid");
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("{}.", i + 2));
            ui.label(RichText::new(format!("{} ({})", clean(p.s("app")), p.i("tid"))).strong());
            ui.label(format!("on {} writes it", p.s("node")));
            if again || (verdict == "deadlock" && i == chain.len() - 1) {
                ui.label(", and is in this chain already.");
            } else if !p.s("waits_for").is_empty() {
                ui.label(", but waits itself for");
                path(ui, p.s("waits_for"));
            } else {
                ui.label(", and is running.");
            }
        });
    }
    let holders = w.list("holders");
    let conclusion = match verdict {
        "deadlock" => Some((
            Tone::Bad,
            "Circular wait. Release an app or commit a file to break it.",
        )),
        "running" => Some((
            Tone::Good,
            "Ends when the writer writes or commits the file.",
        )),
        "no_producer" if !chain.is_empty() => Some((
            Tone::Warn,
            "No connected app writes the last file of the chain.",
        )),
        "no_producer" if !holders.is_empty() => Some((
            Tone::Warn,
            "The file has no writer: the wait will not end by itself.",
        )),
        "no_producer" => Some((
            Tone::Warn,
            "The file does not exist and has no writer. Its producer has not started, has ended, or uses another path.",
        )),
        _ => None,
    };
    if let Some((tone, text)) = conclusion {
        notice(ui, tone, text);
    }
    if !holders.is_empty() {
        heading(ui, "File copies");
        for f in holders {
            ui.horizontal_wrapped(|ui| {
                node_link(ui, acts, f.s("node"));
                ui.label(bytes(f.f("size")));
                file_state(ui, f);
                if !f.b("directory") && ui.small_button("View").clicked() {
                    acts.push(Act::Content(f.s("node").into(), w.s("path").into()));
                }
            });
        }
    }
    let uncommitted = open_holders(w);
    if w.b("releasable") || !uncommitted.is_empty() {
        heading(ui, "Actions");
        if w.b("releasable") {
            ui.label(format!("• Release: {}.", w.s("effect")));
        }
        if !uncommitted.is_empty() {
            ui.label("• Commit file: marks it as complete, with its current content.");
        }
        ui.horizontal(|ui| wait_buttons(ui, acts, w));
    }
}

fn file(
    app: &mut App,
    ui: &mut Ui,
    acts: &mut Vec<Act>,
    look: &Look,
    node: &str,
    memory: bool,
    name: &str,
) -> bool {
    let key = format!("{node}\n{memory}\n{name}\n{}", look.get("files")["read"]);
    if app.file.as_ref().is_none_or(|(known, _)| *known != key) {
        app.file = Some((key.clone(), app.dash.file(node, name, Some(memory))));
    }
    let f = app
        .file
        .as_ref()
        .map(|(_, f)| f.clone())
        .unwrap_or_default();
    if f.is_null() {
        return false;
    }
    path(ui, name);
    file_state(ui, &f);
    if !f.b("directory") {
        ui.horizontal(|ui| {
            if ui.button("View content").clicked() {
                acts.push(Act::Content(node.into(), name.into()));
            }
            if !f.b("committed") && ui.add(fmt::danger("Commit")).clicked() {
                acts.push(Act::Commit(vec![(node.into(), name.into())]));
            }
        });
    }
    egui::Grid::new("file detail")
        .num_columns(2)
        .spacing([12.0, 4.0])
        .show(ui, |ui| {
            field(ui, "Server", |ui| {
                node_link(ui, acts, node);
                ui.label(if memory { ", memory" } else { ", disk" });
            });
            if !f.b("directory") {
                field(ui, "Size", |ui| drop(ui.label(bytes(f.f("size")))));
                if memory && f.i("stored") != f.i("size") {
                    field(ui, "Local size", |ui| drop(ui.label(bytes(f.f("stored")))));
                }
            }
            if f.has("writing") {
                field(ui, "Write rate", |ui| growth(ui, look, &f));
            }
            if !f.s("home").is_empty() && f.s("home") != node {
                field(ui, "Home", |ui| node_link(ui, acts, f.s("home")));
            }
        });
    let open = f.list("open");
    if !open.is_empty() {
        heading(ui, "Open by");
        for o in open.iter().take(200) {
            ui.horizontal(|ui| {
                let name = look
                    .find_app(node, o.i("tid"))
                    .map_or("disconnected app".to_string(), |a| clean(a.s("app")));
                ui.label(RichText::new(name).strong());
                ui.label(quiet(format!(
                    "thread {}, descriptor {}",
                    o.i("tid"),
                    o.i("fd")
                )));
            });
        }
    }
    let waits: Vec<&Value> = look
        .list("blocked")
        .iter()
        .filter(|w| w.s("path") == name)
        .collect();
    if !waits.is_empty() {
        heading(ui, "Waiters");
        for w in waits {
            ui.horizontal(|ui| {
                if ui.link(clean(w.s("who"))).clicked() {
                    acts.push(Act::Open(Detail::Wait(
                        w.s("node").into(),
                        w.i("id") as u64,
                    )));
                }
                ui.label(quiet(format!(
                    "on {}, for {}",
                    w.s("node"),
                    duration(look.waited(w))
                )));
            });
        }
    }
    true
}

fn link_detail(ui: &mut Ui, acts: &mut Vec<Act>, look: &Look, a: &str, b: &str) -> bool {
    let l = link(look, a, b);
    if l.apart {
        notice(
            ui,
            Tone::Bad,
            "Not connected: files cannot move between these servers.",
        );
    }
    if ui.button("Measure link").clicked() {
        acts.push(Act::Measure(vec![
            (a.into(), b.into()),
            (b.into(), a.into()),
        ]));
    }
    for (from, to, record) in [(a, b, l.there), (b, a, l.back)] {
        heading(ui, &format!("{from} → {to}"));
        let Some(record) = record else {
            ui.label(quiet("Not measured yet."));
            continue;
        };
        egui::Grid::new(("way", from, to))
            .num_columns(2)
            .spacing([12.0, 4.0])
            .show(ui, |ui| {
                if record.has("ping") {
                    let ping = &record["ping"];
                    field(ui, "Latency", |ui| {
                        ui.label(RichText::new(fmt::latency(ping.f("rtt_us_median"))).strong());
                        ui.label(format!(
                            " between {} and {}",
                            fmt::latency(ping.f("rtt_us_min")),
                            fmt::latency(ping.f("rtt_us_max"))
                        ));
                    });
                }
                if record.has("probe") {
                    let probe = &record["probe"];
                    field(ui, "Bandwidth", |ui| {
                        ui.label(RichText::new(fmt::rate(probe.f("mbit_s"))).strong());
                        ui.label(format!(" with {}", bytes(probe.f("bytes"))));
                    });
                }
                if record.has("error") {
                    field(ui, "Failed", |ui| drop(ui.label(clean(record.s("error")))));
                }
                field(ui, "Measured", |ui| {
                    drop(ui.label(format!("{} ago", look.since(record.i("measured_ms")))))
                });
            });
    }
    // a round trip is of both directions, wherever it is measured from
    let pairs = |record: Option<&Value>, key: &str| -> Vec<[f64; 2]> {
        record.map_or(Vec::new(), |r| {
            r.list(key)
                .iter()
                .map(|p| {
                    [
                        p[0].as_f64().unwrap_or_default(),
                        p[1].as_f64().unwrap_or_default(),
                    ]
                })
                .collect()
        })
    };
    let mut trips = pairs(l.there, "trips");
    trips.extend(pairs(l.back, "trips"));
    trips.sort_by(|x, y| x[0].total_cmp(&y[0]));
    let dark = ui.visuals().dark_mode;
    if trips.len() > 1 {
        heading(ui, "Latency history");
        let series = [Series {
            name: "latency".into(),
            color: fmt::series(dark, "one"),
            dash: Dash::Solid,
            points: trips,
        }];
        charts::line_chart(ui, "trips", &series, fmt::latency, Chart::default());
    }
    let speeds: Vec<Series> = [(a, b, l.there, "one"), (b, a, l.back, "two")]
        .into_iter()
        .map(|(from, to, record, color)| Series {
            name: format!("{from} → {to}"),
            color: fmt::series(dark, color),
            dash: Dash::Solid,
            points: pairs(record, "rates"),
        })
        .filter(|s| !s.points.is_empty())
        .collect();
    if speeds.iter().any(|s| s.points.len() > 1) {
        heading(ui, "Bandwidth history");
        charts::line_chart(ui, "rates", &speeds, fmt::rate, Chart::default());
    }
    if let Some(t) = l.tailnet {
        heading(ui, "Tailnet");
        egui::Grid::new("tailnet of link")
            .num_columns(2)
            .spacing([12.0, 4.0])
            .show(ui, |ui| {
                field(ui, "Path", |ui| drop(ui.label(tailnet_path(t))));
                if !t.s("direct").is_empty() {
                    field(ui, "Address", |ui| drop(ui.label(t.s("direct"))));
                }
                field(ui, "Traffic", |ui| {
                    ui.label(format!(
                        "{} received, {} sent",
                        bytes(t.f("received")),
                        bytes(t.f("sent"))
                    ));
                });
            });
    }
    true
}
