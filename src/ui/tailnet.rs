//! The tailnet: the machines and the join keys of Headscale, and the changes to them.

use std::time::Instant;

use eframe::egui::{self, RichText, Ui};
use serde_json::Value;

use super::fmt::{self, Json, Tone, badge, clean, clock, count, duration, field, notice, quiet};
use super::monitor::{node_link, state_of};
use super::table::{Key, Options, col, kept, table};
use super::{Act, App, Detail, Look};
use crate::headscale::Change;

/// How long a new join key lasts, in hours, and its name.
const LASTS: [(u32, &str); 5] = [
    (1, "1 hour"),
    (24, "1 day"),
    (168, "7 days"),
    (720, "30 days"),
    (2160, "90 days"),
];
const EXITS: [&str; 2] = ["0.0.0.0/0", "::/0"];

#[derive(Default)]
pub struct TailnetState {
    data: Option<Value>,
    error: String,
    /// When it was read last.
    pub at: Option<Instant>,
    pub reading: bool,
    /// A change is being made.
    pub busy: bool,
    /// Only the machines of CAPIO.
    capio: bool,
    pub ask: Option<Ask>,
}

impl TailnetState {
    pub fn read(&mut self, result: Result<Value, String>) {
        match result {
            Ok(data) => (self.data, self.error) = (Some(data), String::new()),
            Err(error) => self.error = error,
        }
        (self.at, self.reading) = (Some(Instant::now()), false);
    }

    fn machines(&self) -> &[Value] {
        self.data.as_ref().map_or(&[], |data| data.list("machines"))
    }

    fn keys(&self) -> &[Value] {
        self.data.as_ref().map_or(&[], |data| data.list("keys"))
    }
}

/// A change that a button asks for.
#[derive(Clone, Debug)]
pub struct Asked {
    pub what: &'static str,
    pub id: u64,
    pub route: String,
}

fn asked(what: &'static str, id: u64) -> Act {
    Act::Tailnet(Asked {
        what,
        id,
        route: String::new(),
    })
}

/// What the dialog of a change asks for.
enum Form {
    Nothing,
    Rename {
        name: String,
    },
    Tags {
        tags: String,
    },
    CreateKey {
        user: Option<u64>,
        tags: String,
        hours: u32,
        reusable: bool,
        ephemeral: bool,
    },
    Routes {
        routes: Vec<String>,
    },
}

/// The dialog of a change: what it does, and what it needs.
pub struct Ask {
    what: &'static str,
    id: u64,
    /// The name of the machine, for the events.
    name: String,
    title: String,
    items: Vec<String>,
    text: String,
    action: String,
    danger: bool,
    form: Form,
}

/// The number of a machine, a key or a user: Headscale writes it as text.
fn id_of(v: &Value) -> u64 {
    match &v["id"] {
        Value::String(text) => text.parse().unwrap_or_default(),
        other => other.as_u64().unwrap_or_default(),
    }
}

fn same(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

/// The CAPIO server that runs on a machine, if any is listed.
fn server<'a>(look: &'a Look, m: &Value) -> Option<&'a Value> {
    look.list("servers").iter().find(|s| {
        let host = if s["machine"].s("host").is_empty() {
            s.s("node")
        } else {
            s["machine"].s("host")
        };
        [s.s("node"), host]
            .iter()
            .any(|name| same(name, m.s("name")) || same(name, m.s("hostname")))
    })
}

fn runs(s: Option<&Value>) -> bool {
    s.is_some_and(|s| !["offline", "no_server"].contains(&s.s("state")))
}

fn pending(m: &Value) -> Vec<&str> {
    let approved = fmt::strings(m.list("approved"));
    fmt::strings(m.list("routes"))
        .into_iter()
        .filter(|r| !approved.contains(r))
        .collect()
}

fn is_capio(look: &Look, m: &Value) -> bool {
    let tag = look
        .dash
        .facts()
        .tailnet
        .as_ref()
        .map(|t| t.tag.clone())
        .unwrap_or_default();
    runs(server(look, m))
        || (!tag.is_empty() && fmt::strings(m.list("tags")).contains(&tag.as_str()))
}

fn expiry(ui: &mut Ui, look: &Look, text: &str) {
    match fmt::parse_time(text) {
        None => drop(ui.label("never")),
        Some(at) if at <= look.now => {
            drop(ui.label(RichText::new("expired").color(fmt::tone(ui, Tone::Bad))))
        }
        Some(at) => drop(
            ui.label(format!("in {}", duration((at - look.now) as f64 / 1000.0)))
                .on_hover_text(clock(at)),
        ),
    }
}

fn online(ui: &mut Ui, look: &Look, m: &Value) {
    if m.b("online") {
        badge(ui, ("●", "online", Tone::Good), None);
    } else {
        let seen =
            fmt::parse_time(m.s("last_seen")).map(|at| duration((look.now - at) as f64 / 1000.0));
        badge(ui, ("○", "offline", Tone::Off), seen);
    }
}

fn owner(m: &Value) -> String {
    let tags = fmt::strings(m.list("tags"));
    if !tags.is_empty() {
        tags.join(", ")
    } else if m.s("user").is_empty() {
        "–".into()
    } else {
        m.s("user").to_string()
    }
}

fn key_state(look: &Look, k: &Value) -> (&'static str, &'static str, Tone) {
    if fmt::parse_time(k.s("expiry")).is_some_and(|at| at <= look.now) {
        ("○", "expired", Tone::Off)
    } else if k.b("used") && !k.b("reusable") {
        ("○", "used", Tone::Off)
    } else {
        ("●", "valid", Tone::Good)
    }
}

pub fn view(app: &mut App, ui: &mut Ui, look: &Look) {
    let Some(facts) = look.dash.facts().tailnet.clone() else {
        fmt::panel(
            ui,
            "Tailnet",
            |_| {},
            |ui| {
                drop(ui.label(quiet(
                    "Start capio-tools with --headscale to see the tailnet.",
                )))
            },
        );
        return;
    };
    if app.tailnet.data.is_none() {
        fmt::panel(
            ui,
            "Tailnet",
            |_| {},
            |ui| {
                if app.tailnet.error.is_empty() {
                    ui.label(quiet("Loading…"));
                } else {
                    notice(ui, Tone::Bad, &app.tailnet.error);
                }
            },
        );
        return;
    }
    if !app.tailnet.error.is_empty() {
        notice(
            ui,
            Tone::Bad,
            &format!("Out of date: {}", app.tailnet.error),
        );
    }
    if !facts.manages {
        notice(
            ui,
            Tone::Plain,
            "Read-only. Start with --headscale-manage to make changes.",
        );
    }
    ui.horizontal(|ui| {
        let search = ui.add(
            egui::TextEdit::singleline(&mut app.filter)
                .hint_text("Filter ( / )")
                .desired_width(220.0),
        );
        if std::mem::take(&mut app.focus_filter) {
            search.request_focus();
        }
        ui.checkbox(&mut app.tailnet.capio, "CAPIO only");
    });
    ui.add_space(8.0);
    let machines = app.tailnet.machines().to_vec();
    let mut rows = kept(&machines, &app.filter, "", |m| {
        let mut words: Vec<String> = [m.s("name"), m.s("hostname"), m.s("user")]
            .map(String::from)
            .to_vec();
        words.extend(fmt::strings(m.list("tags")).into_iter().map(String::from));
        words.extend(
            fmt::strings(m.list("addresses"))
                .into_iter()
                .map(String::from),
        );
        words.push(if m.b("online") { "online" } else { "offline" }.into());
        words
    });
    let capio_only = app.tailnet.capio;
    rows.retain(|m| {
        (!capio_only || is_capio(look, m))
            && (app.server.is_empty() || server(look, m).is_some_and(|s| s.s("node") == app.server))
    });
    let routes = machines.iter().filter(|m| !pending(m).is_empty()).count();
    fmt::panel(
        ui,
        &format!("Machines ({})", rows.len()),
        |ui| {
            if routes > 0 {
                ui.label(
                    RichText::new(format!(
                        "{} with unapproved routes",
                        count(routes, "machine")
                    ))
                    .color(fmt::tone(ui, Tone::Warn)),
                );
            }
        },
        |ui| {
            let cols = [
                col("name", "Machine", |ui, m, acts| {
                    if ui.link(clean(m.s("name"))).clicked() {
                        acts.push(Act::Open(Detail::Machine(id_of(m))));
                    }
                })
                .sort(|m| Key::T(m.s("name").into())),
                col("state", "State", |ui, m, _| online(ui, look, m))
                    .sort(|m| Key::N(if m.b("online") { 0.0 } else { 1.0 })),
                col("capio", "CAPIO", |ui, m, _| {
                    match server(look, m).filter(|s| runs(Some(s))) {
                        Some(s) => badge(ui, state_of(s.s("state")), None),
                        None => drop(ui.label("–")),
                    }
                })
                .sort(|m| Key::N(if runs(server(look, m)) { 0.0 } else { 1.0 })),
                col("owner", "User or tags", |ui, m, _| drop(ui.label(owner(m))))
                    .sort(|m| Key::T(owner(m))),
                col("address", "Address", |ui, m, _| {
                    ui.label(
                        m.list("addresses")
                            .first()
                            .and_then(Value::as_str)
                            .unwrap_or("–"),
                    );
                })
                .sort(|m| {
                    Key::T(
                        m.list("addresses")
                            .first()
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .into(),
                    )
                }),
                col("routes", "Routes", |ui, m, _| {
                    let all = m.list("routes").len();
                    if all == 0 {
                        ui.label("–");
                    } else {
                        let open = pending(m).len();
                        let mut text = RichText::new(format!("{} of {all}", all - open));
                        if open > 0 {
                            text = text.color(fmt::tone(ui, Tone::Warn));
                        }
                        ui.label(text);
                    }
                })
                .sort(|m| Key::N(m.list("routes").len() as f64))
                .number(),
                col("expiry", "Login expiry", |ui, m, _| {
                    expiry(ui, look, m.s("expiry"))
                })
                .sort(|m| {
                    Key::N(fmt::parse_time(m.s("expiry")).map_or(f64::INFINITY, |t| t as f64))
                }),
            ];
            let empty = if machines.is_empty() {
                "No machines."
            } else {
                "No match."
            };
            let faded = |m: &Value| !m.b("online");
            let state = app.tables.entry("machines".into()).or_default();
            table(
                ui,
                "machines",
                state,
                &cols,
                &rows,
                &mut app.acts,
                Options {
                    empty,
                    faded: Some(&faded),
                    ..Default::default()
                },
            );
        },
    );
    ui.add_space(8.0);
    let keys = app.tailnet.keys().to_vec();
    let key_rows: Vec<&Value> = keys.iter().collect();
    fmt::panel_with(
        ui,
        &format!("Join keys ({})", keys.len()),
        app,
        |ui, app| {
            if facts.manages && ui.add(fmt::main_button(ui, "New key")).clicked() {
                app.acts.push(asked("create_key", 0));
            }
        },
        |ui, app| {
            let mut cols = vec![
                col("key", "Key", |ui, k, _| {
                    drop(ui.label(RichText::new(k.s("key")).monospace()))
                })
                .sort(|k| Key::T(k.s("key").into())),
                col("state", "State", |ui, k, _| {
                    badge(ui, key_state(look, k), None)
                })
                .sort(|k| Key::T(key_state(look, k).1.into())),
                col("owner", "User or tags", |ui, k, _| drop(ui.label(owner(k))))
                    .sort(|k| Key::T(owner(k))),
                col("kind", "Type", |ui, k, _| {
                    let kind = if k.b("reusable") {
                        "reusable"
                    } else {
                        "single use"
                    };
                    ui.label(if k.b("ephemeral") {
                        format!("{kind}, ephemeral")
                    } else {
                        kind.to_string()
                    });
                })
                .sort(|k| Key::T(format!("{}{}", k.b("reusable"), k.b("ephemeral")))),
                col("expiry", "Expiry", |ui, k, _| {
                    expiry(ui, look, k.s("expiry"))
                })
                .sort(|k| {
                    Key::N(fmt::parse_time(k.s("expiry")).map_or(f64::INFINITY, |t| t as f64))
                }),
                col("created", "Created", |ui, k, _| {
                    ui.label(fmt::parse_time(k.s("created")).map_or("–".into(), clock));
                })
                .sort(|k| Key::N(fmt::parse_time(k.s("created")).unwrap_or(0) as f64)),
            ];
            if facts.manages {
                cols.push(col("actions", "", |ui, k, acts| {
                    let id = id_of(k);
                    if key_state(look, k).1 == "valid" && ui.small_button("Expire").clicked() {
                        acts.push(asked("expire_key", id));
                    }
                    if ui.add(fmt::danger("Delete").small()).clicked() {
                        acts.push(asked("delete_key", id));
                    }
                }));
            }
            let state = app.tables.entry("keys".into()).or_default();
            table(
                ui,
                "keys",
                state,
                &cols,
                &key_rows,
                &mut app.acts,
                Options {
                    empty: "No join keys.",
                    ..Default::default()
                },
            );
        },
    );
}

/// The details of a machine; false if it is not in the tailnet.
pub fn machine(app: &mut App, ui: &mut Ui, acts: &mut Vec<Act>, look: &Look, id: u64) -> bool {
    let Some(m) = app
        .tailnet
        .machines()
        .iter()
        .find(|m| id_of(m) == id)
        .cloned()
    else {
        if app.tailnet.data.is_none() && app.tailnet.error.is_empty() {
            ui.label(quiet("Loading…"));
            return true;
        }
        return false;
    };
    let manages = look
        .dash
        .facts()
        .tailnet
        .as_ref()
        .is_some_and(|t| t.manages);
    ui.label(RichText::new(clean(m.s("name"))).strong().size(16.0));
    online(ui, look, &m);
    if manages {
        ui.horizontal_wrapped(|ui| {
            if ui.button("Rename").clicked() {
                acts.push(asked("rename", id));
            }
            if ui.button("Edit tags").clicked() {
                acts.push(asked("tags", id));
            }
            if fmt::parse_time(m.s("expiry")).is_some() && ui.button("Disable expiry").clicked() {
                acts.push(asked("keep_login", id));
            }
            if ui.add(fmt::danger("Expire login")).clicked() {
                acts.push(asked("expire", id));
            }
            if ui.add(fmt::danger("Delete")).clicked() {
                acts.push(asked("delete", id));
            }
        });
    }
    let s = server(look, &m);
    egui::Grid::new("machine")
        .num_columns(2)
        .spacing([12.0, 4.0])
        .show(ui, |ui| {
            if m.s("hostname") != m.s("name") {
                field(ui, "Hostname", |ui| drop(ui.label(clean(m.s("hostname")))));
            }
            field(ui, "Addresses", |ui| {
                drop(ui.label(fmt::strings(m.list("addresses")).join(" ")))
            });
            if !m.s("user").is_empty() {
                field(ui, "User", |ui| drop(ui.label(clean(m.s("user")))));
            }
            let tags = fmt::strings(m.list("tags"));
            if !tags.is_empty() {
                field(ui, "Tags", |ui| drop(ui.label(tags.join(" "))));
            }
            field(ui, "Login expiry", |ui| expiry(ui, look, m.s("expiry")));
            if let Some(created) = fmt::parse_time(m.s("created")) {
                field(ui, "Joined", |ui| drop(ui.label(clock(created))));
            }
            if !m.b("online")
                && let Some(seen) = fmt::parse_time(m.s("last_seen"))
            {
                field(ui, "Last seen", |ui| drop(ui.label(clock(seen))));
            }
            if runs(s)
                && let Some(s) = s
            {
                field(ui, "CAPIO", |ui| {
                    node_link(ui, acts, s.s("node"));
                    badge(ui, state_of(s.s("state")), None);
                });
            }
        });
    let routes = fmt::strings(m.list("routes"));
    if !routes.is_empty() {
        ui.add_space(8.0);
        ui.label(RichText::new("Routes").strong());
        let approved = fmt::strings(m.list("approved"));
        for r in routes {
            ui.horizontal(|ui| {
                ui.label(RichText::new(r).monospace());
                let on = approved.contains(&r);
                badge(
                    ui,
                    if on {
                        ("●", "approved", Tone::Good)
                    } else {
                        ("◌", "not approved", Tone::Warn)
                    },
                    None,
                );
                if EXITS.contains(&r) {
                    ui.label(quiet("exit node"));
                }
                if manages
                    && ui
                        .small_button(if on { "Withdraw" } else { "Approve" })
                        .clicked()
                {
                    acts.push(Act::Tailnet(Asked {
                        what: "routes",
                        id,
                        route: r.to_string(),
                    }));
                }
            });
        }
    }
    true
}

/// What a change breaks for the CAPIO server of the machine.
fn losses(look: &Look, m: &Value) -> Vec<String> {
    let Some(s) = server(look, m).filter(|s| runs(Some(s))) else {
        return Vec::new();
    };
    let node = s.s("node");
    let apps: Vec<&Value> = look
        .list("apps")
        .iter()
        .filter(|a| a.s("node") == node)
        .collect();
    let lost = if look.live().len() > 1 {
        "which the other servers lose"
    } else {
        "the only one up"
    };
    let mut items = vec![format!("CAPIO server {node}, {lost}")];
    items.extend(
        apps.iter()
            .take(10)
            .map(|a| format!("App {} ({})", a.s("app"), a.i("tid"))),
    );
    if apps.len() > 10 {
        items.push(format!("and {} more apps", apps.len() - 10));
    }
    items
}

/// What to ask before a change; none if what it is about is gone.
pub fn ask(look: &Look, state: &TailnetState, asked: Asked) -> Option<Ask> {
    let Asked { what, id, route } = asked;
    let tag = look
        .dash
        .facts()
        .tailnet
        .as_ref()
        .map(|t| t.tag.clone())
        .unwrap_or_default();
    let base = |name: &str, title: String, action: &str, danger: bool, text: String| Ask {
        what,
        id,
        name: name.to_string(),
        title,
        items: Vec::new(),
        text,
        action: action.into(),
        danger,
        form: Form::Nothing,
    };
    if what == "create_key" {
        let mut it = base("", "New join key".into(), "Create", false,
            "Machines that join with tags belong to no user, and the access policy must define the tags. An ephemeral machine is removed when it goes offline.".into());
        it.form = Form::CreateKey {
            user: None,
            tags: tag,
            hours: 24,
            reusable: false,
            ephemeral: false,
        };
        return Some(it);
    }
    if what == "expire_key" || what == "delete_key" {
        let k = state.keys().iter().find(|k| id_of(k) == id)?;
        let word = if what == "expire_key" {
            "Expire"
        } else {
            "Delete"
        };
        let mut it = base(
            "",
            format!("{word} join key?"),
            word,
            true,
            "No machine can join with it any more. The machines that joined stay.".into(),
        );
        it.items = vec![k.s("key").to_string()];
        return Some(it);
    }
    let m = state.machines().iter().find(|m| id_of(m) == id)?;
    let name = m.s("name");
    let runs_here = server(look, m).filter(|s| runs(Some(s)));
    Some(match what {
        "rename" => {
            let mut it = base(
                name,
                format!("Rename {name}"),
                "Rename",
                false,
                "Its DNS name in the tailnet changes too. What uses the old name stops finding it."
                    .into(),
            );
            it.items = runs_here
                .map(|s| format!("It runs the CAPIO server {}", s.s("node")))
                .into_iter()
                .collect();
            it.form = Form::Rename { name: name.into() };
            it
        }
        "tags" => {
            let tags = fmt::strings(m.list("tags"));
            let mut text = String::new();
            if tags.is_empty() {
                let user = if m.s("user").is_empty() {
                    "its user"
                } else {
                    m.s("user")
                };
                text += &format!(
                    "It then belongs to its tags and no longer to {user}. This cannot be undone. "
                );
            }
            text += "Only the tags that the access policy defines are accepted, and its rules may depend on them.";
            if !tag.is_empty() {
                text += &format!(" CAPIO servers find each other by {tag}.");
            }
            let mut it = base(name, format!("Tags of {name}"), "Save", false, text);
            it.form = Form::Tags {
                tags: tags.join(" "),
            };
            it
        }
        "keep_login" => base(
            name,
            format!("Disable the login expiry of {name}?"),
            "Disable expiry",
            false,
            "The machine stays in the tailnet until it is expired or deleted.".into(),
        ),
        "expire" => {
            let mut it = base(
                name,
                format!("Expire the login of {name}?"),
                "Expire login",
                true,
                "It leaves the tailnet until it logs in again.".into(),
            );
            it.items = losses(look, m);
            it
        }
        "delete" => {
            let mut it = base(
                name,
                format!("Delete {name}?"),
                "Delete",
                true,
                "It leaves the tailnet for good, and must join again as a new machine.".into(),
            );
            it.items = losses(look, m);
            it
        }
        "routes" => {
            let all = fmt::strings(m.list("routes"));
            let approved: Vec<&str> = fmt::strings(m.list("approved"));
            let on = approved.contains(&route.as_str());
            // the two routes of an exit node go together
            let these: Vec<String> = if EXITS.contains(&route.as_str()) {
                EXITS
                    .iter()
                    .filter(|r| all.contains(r))
                    .map(|r| r.to_string())
                    .collect()
            } else {
                vec![route.clone()]
            };
            let mut routes: Vec<String> = approved
                .iter()
                .filter(|r| !these.iter().any(|t| t == *r))
                .map(|r| r.to_string())
                .collect();
            if !on {
                routes.extend(these.iter().cloned());
            }
            let word = if on { "Withdraw" } else { "Approve" };
            let text = if on {
                "The tailnet no longer reaches these addresses through the machine."
            } else {
                "The tailnet reaches these addresses through the machine."
            };
            let mut it = base(
                name,
                format!("{word} {} of {name}?", count(these.len(), "route")),
                word,
                on,
                text.into(),
            );
            it.items = these;
            it.form = Form::Routes { routes };
            it
        }
        _ => return None,
    })
}

/// Tags as Headscale takes them, each with `tag:`.
fn split(text: &str) -> Vec<String> {
    let mut tags: Vec<String> = Vec::new();
    for word in text
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|w| !w.is_empty())
    {
        let tag = if word.starts_with("tag:") {
            word.to_string()
        } else {
            format!("tag:{word}")
        };
        if !tags.contains(&tag) {
            tags.push(tag);
        }
    }
    tags
}

impl Ask {
    /// The change to send for what the user gave.
    fn change(&self) -> Option<Change> {
        let id = self.id;
        Some(match (self.what, &self.form) {
            (
                "create_key",
                Form::CreateKey {
                    user,
                    tags,
                    hours,
                    reusable,
                    ephemeral,
                },
            ) => Change::CreateKey {
                user: *user,
                tags: split(tags),
                reusable: *reusable,
                ephemeral: *ephemeral,
                hours: *hours,
            },
            ("expire_key", _) => Change::ExpireKey { id },
            ("delete_key", _) => Change::DeleteKey { id },
            ("rename", Form::Rename { name }) => Change::Rename {
                id,
                name: name.trim().to_string(),
            },
            ("tags", Form::Tags { tags }) => Change::Tags {
                id,
                tags: split(tags),
            },
            ("keep_login", _) => Change::KeepLogin { id },
            ("expire", _) => Change::Expire { id },
            ("delete", _) => Change::Delete { id },
            ("routes", Form::Routes { routes }) => Change::Routes {
                id,
                routes: routes.clone(),
            },
            _ => return None,
        })
    }
}

pub fn ask_dialog(app: &mut App, ctx: &egui::Context, _look: &Look) {
    let Some(mut it) = app.tailnet.ask.take() else {
        return;
    };
    let users: Vec<(u64, String)> = (app.tailnet.data.as_ref())
        .map(|d| {
            d.list("users")
                .iter()
                .map(|u| (id_of(u), u.s("name").to_string()))
                .collect()
        })
        .unwrap_or_default();
    let (mut open, mut go) = (true, false);
    let modal = egui::Modal::new(egui::Id::unique("tailnet ask")).show(ctx, |ui| {
        ui.set_max_width(560.0);
        ui.heading(it.title.as_str());
        for item in &it.items {
            ui.label(format!("• {}", clean(item)));
        }
        match &mut it.form {
            Form::Nothing | Form::Routes { .. } => {}
            Form::Rename { name } => {
                ui.label("Name");
                ui.text_edit_singleline(name);
            }
            Form::Tags { tags } => {
                ui.label("Tags");
                ui.add(egui::TextEdit::singleline(tags).hint_text("tag:capio"));
            }
            Form::CreateKey {
                user,
                tags,
                hours,
                reusable,
                ephemeral,
            } => {
                egui::Grid::new("new key").num_columns(2).show(ui, |ui| {
                    ui.label("User");
                    let shown = user
                        .and_then(|id| users.iter().find(|(u, _)| *u == id))
                        .map_or("none, tags only".to_string(), |(_, n)| n.clone());
                    egui::ComboBox::from_id_salt("key user")
                        .selected_text(shown)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(user, None, "none, tags only");
                            for (id, name) in &users {
                                ui.selectable_value(user, Some(*id), name);
                            }
                        });
                    ui.end_row();
                    ui.label("Tags");
                    ui.add(egui::TextEdit::singleline(tags).hint_text("tag:capio"));
                    ui.end_row();
                    ui.label("Expiry");
                    let shown = LASTS
                        .iter()
                        .find(|(h, _)| h == hours)
                        .map_or("", |(_, n)| n);
                    egui::ComboBox::from_id_salt("key expiry")
                        .selected_text(shown)
                        .show_ui(ui, |ui| {
                            for (h, name) in LASTS {
                                ui.selectable_value(hours, h, name);
                            }
                        });
                    ui.end_row();
                });
                ui.checkbox(reusable, "Reusable");
                ui.checkbox(ephemeral, "Ephemeral");
            }
        }
        ui.label(quiet(it.text.as_str()));
        ui.separator();
        ui.horizontal(|ui| {
            let button = if it.danger {
                fmt::danger(&it.action)
            } else {
                fmt::main_button(ui, &it.action)
            };
            if ui.add_enabled(!app.tailnet.busy, button).clicked() {
                go = true;
            }
            if ui.button("Cancel").clicked() {
                open = false;
            }
        });
    });
    if modal.should_close() {
        open = false;
    }
    if go {
        if let Some(change) = it.change() {
            let deleted = it.what == "delete";
            app.change_tailnet(it.name.clone(), change, deleted);
        }
        return;
    }
    if open {
        app.tailnet.ask = Some(it);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_numbers_of_headscale_are_read_as_text_too() {
        assert_eq!(id_of(&serde_json::json!({"id": "17"})), 17);
        assert_eq!(id_of(&serde_json::json!({"id": 5})), 5);
    }

    #[test]
    fn tags_are_named_as_headscale_takes_them() {
        assert_eq!(split("capio, tag:gpu capio"), ["tag:capio", "tag:gpu"]);
        assert!(split("  ").is_empty());
    }
}
