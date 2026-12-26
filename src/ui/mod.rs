//! The window: the tools, the monitor, and the dialogs. Drawn with egui, in this process. What waits
//! for a server runs in a thread of its own, which sends its answer back as a `Msg`.

mod canvas;
mod charts;
mod details;
mod docs;
mod fmt;
mod home;
mod monitor;
mod network;
mod reply;
mod settings;
mod store;
mod style;
mod table;
mod tailnet;
mod traffic;
#[cfg(target_os = "macos")]
mod webview;
mod workflow;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use anyhow::Result;
use eframe::egui::{self, Color32, Key as K, RichText, Ui};
use serde_json::Value;

use crate::content::Block;
use crate::dashboard::{Dashboard, Outcome};
use fmt::{Json, Tone, clean, count, duration, quiet};
use table::TableState;

/// The places of the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum View {
    Docs,
    Overview,
    Apps,
    Files,
    Blocked,
    Network,
    Events,
    Console,
    Tailnet,
    CapioCl,
    Configuration,
    /// The manual, in the window (macOS).
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Manual,
}

/// The views of the monitor, in the order of their keys.
const MONITOR: [(View, &str); 8] = [
    (View::Overview, "Overview"),
    (View::Apps, "Apps"),
    (View::Files, "Files"),
    (View::Blocked, "Blocked"),
    (View::Network, "Network"),
    (View::Events, "Events"),
    (View::Console, "Console"),
    (View::Tailnet, "Tailnet"),
];

impl View {
    /// The title of the page, and what it is for.
    fn heading(self) -> (&'static str, &'static str) {
        match self {
            View::Docs => ("Documentation", "The guides of each component of CAPIO."),
            View::Manual => (
                "Manual",
                "The guides and the reference of each component of CAPIO.",
            ),
            View::Overview => (
                "Overview",
                "The servers of the workflow, what is blocked, and the network.",
            ),
            View::Apps => (
                "Applications",
                "The processes that are connected to the servers, and those that were.",
            ),
            View::Files => ("Files", "What the servers hold, in memory and on disk."),
            View::Blocked => (
                "Blocked",
                "The applications that wait, why, and what releases them.",
            ),
            View::Network => (
                "Network",
                "The links between the servers: latency, bandwidth and traffic.",
            ),
            View::Events => ("Events", "What changed, as it happened."),
            View::Console => ("Console", "Requests to the control service of a server."),
            View::Tailnet => (
                "Tailnet",
                "The machines and the join keys of the Headscale tailnet.",
            ),
            View::CapioCl => (
                "CAPIO-CL",
                "The files of a workflow: who writes them, who reads them, and when they are complete.",
            ),
            View::Configuration => (
                "Server configuration",
                "The configuration file of the CAPIO server, capio.yaml, step by step.",
            ),
        }
    }

    fn icon(self) -> &'static str {
        match self {
            View::Docs => "📚",
            View::Manual => "📖",
            View::Overview => "◈",
            View::Apps => "▣",
            View::Files => "📁",
            View::Blocked => "⏳",
            View::Network => "🖧",
            View::Events => "☰",
            View::Console => "⌨",
            View::Tailnet => "🌐",
            View::CapioCl => "🔀",
            View::Configuration => "⚙",
        }
    }

    /// The name and what it is, for a tool that is not of the monitor.
    fn tool(self) -> Option<(&'static str, &'static str)> {
        match self {
            View::Docs => Some(("Documentation", "Guides of the CAPIO components")),
            View::Manual => Some(("Manual", "The CAPIO manual")),
            View::CapioCl => Some(("CAPIO-CL", "Workflow file editor")),
            View::Configuration => Some((
                "CAPIO configuration",
                "Server configuration file (capio.yaml)",
            )),
            _ => None,
        }
    }
}

/// What the side of the window shows the details of.
#[derive(Clone, Debug, PartialEq)]
pub enum Detail {
    Server(String),
    App(String, i64),
    /// The server, whether in memory, and the path.
    File(String, bool, String),
    Wait(String, u64),
    Link(String, String),
    Machine(u64),
}

/// What a click asks for. The views collect them while they are drawn, and the app does them after.
pub enum Act {
    Open(Detail),
    CloseDetail,
    Go(View),
    /// A view, with only the rows of this server.
    GoServer(View, String),
    Release(Vec<(String, u64)>),
    Commit(Vec<(String, String)>),
    Measure(Vec<(String, String)>),
    Config(String),
    Content(String, String),
    Locate,
    Pause,
    Help,
    /// A page of the manual, as `capio/capio_user.html#anchor`.
    Manual(String),
    Browse(String),
    Traffic(String),
    Files {
        grouped: bool,
        within: Option<String>,
    },
    Tailnet(tailnet::Asked),
    EditRule(Option<String>),
}

/// What a thread tells the window.
enum Msg {
    Outcomes(Vec<Outcome>),
    Config(String, Result<Value, String>),
    Content(u64, Result<Block, String>),
    Tailnet(Result<Value, String>),
    TailnetChanged(Result<(String, Option<String>), String>, bool),
    Connected(Result<String, String>),
    Console(u64, Result<Value, String>, u128),
    Options(Result<Value, String>),
}

/// What a confirmation leads to.
enum Pending {
    Release(Vec<(String, u64)>),
    Commit(Vec<(String, String)>),
    Console(String, String, String),
    NewWorkflow,
    NewSettings,
}

enum Dialog {
    Confirm {
        title: String,
        items: Vec<String>,
        text: String,
        action: String,
        then: Pending,
    },
    Config {
        node: String,
        result: Option<Result<Vec<(String, String)>, String>>,
        filter: String,
    },
    Content(ContentView),
    Locate,
    Key(String),
    Help,
}

/// The content of a file, a block at a time.
struct ContentView {
    node: String,
    path: String,
    token: u64,
    block: Option<Block>,
    status: String,
    plain: bool,
    jump: String,
}

/// The form that asks where the servers are.
#[derive(Default)]
struct Locate {
    config: String,
    paths: Vec<String>,
    phase: Phase,
    error: String,
    guessed: bool,
    /// What libtailscale logged while the monitor joined the tailnet, last.
    log: Vec<String>,
    /// The Overview shows the form, where it would tell why no server answers.
    asking: bool,
    /// The field of the path takes the keyboard.
    focus: bool,
}

/// How far a connection is. The dialog shows a spinner until a server answers, then closes: the
/// servers may start long after the monitor. Only a configuration that cannot be read ends it.
#[derive(Clone, Copy, Default, PartialEq)]
enum Phase {
    #[default]
    Idle,
    /// The configuration is read.
    Reading,
    /// The servers that it names are looked for, since then.
    Waiting(Instant),
}

#[derive(Default)]
struct FilesState {
    data: Option<Value>,
    grouped: bool,
    within: Option<String>,
    asked: String,
}

struct Entry {
    id: u64,
    asked: String,
    ms: i64,
    took: u128,
    result: Option<Result<Value, String>>,
    raw: bool,
}

struct Console {
    node: String,
    request: String,
    args: String,
    log: Vec<Entry>,
    busy: bool,
}

struct Toast {
    text: String,
    ok: bool,
    until: Instant,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Theme {
    System,
    Light,
    Dark,
}

impl Theme {
    fn name(self) -> &'static str {
        match self {
            Theme::System => "system",
            Theme::Light => "light",
            Theme::Dark => "dark",
        }
    }
}

/// Whether the data of a server is late, and since when it is or is on time again.
#[derive(Clone, Copy, Default)]
struct Late {
    late: bool,
    since: i64,
}

/// What the dashboard sent last, and what came while the window was paused.
#[derive(Default)]
struct Live {
    sections: HashMap<&'static str, Arc<Value>>,
    waiting: HashMap<&'static str, Arc<Value>>,
    revision: u64,
    /// The time of the dashboard less that of the window.
    offset: i64,
    paused: bool,
    paused_at: i64,
    late: HashMap<String, Late>,
}

/// What the views read while they are drawn.
pub struct Look {
    sections: HashMap<&'static str, Arc<Value>>,
    /// Now, for the ages: the time when the window was paused, if it is.
    pub now: i64,
    late: HashSet<String>,
    pub dash: Arc<Dashboard>,
}

static NULL: Value = Value::Null;

impl Look {
    pub fn get(&self, name: &str) -> &Value {
        self.sections.get(name).map_or(&NULL, |section| section)
    }

    pub fn list(&self, name: &str) -> &[Value] {
        self.get(name)
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default()
    }

    /// The servers that answer.
    pub fn live(&self) -> Vec<&Value> {
        let servers = self.list("servers").iter();
        servers.filter(|s| s.has("info")).collect()
    }

    pub fn since(&self, ms: i64) -> String {
        duration((self.now - ms) as f64 / 1000.0)
    }

    /// How long a wait has been going on: it goes on between two refreshes.
    pub fn waited(&self, row: &Value) -> f64 {
        let taken = row["taken_ms"].as_i64().unwrap_or(self.now);
        row.f("seconds") + (self.now - taken).max(0) as f64 / 1000.0
    }

    pub fn find_wait(&self, node: &str, id: u64) -> Option<&Value> {
        let waits = self.list("blocked").iter();
        waits
            .into_iter()
            .find(|w| w.s("node") == node && w["id"].as_u64() == Some(id))
    }

    pub fn find_app(&self, node: &str, tid: i64) -> Option<&Value> {
        let apps = self.list("apps").iter();
        apps.into_iter()
            .find(|a| a.s("node") == node && a.i("tid") == tid)
    }

    pub fn is_late(&self, node: &str) -> bool {
        self.late.contains(node)
    }
}

pub struct App {
    dash: Arc<Dashboard>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    ctx: egui::Context,
    live: Live,
    view: View,
    detail: Option<Detail>,
    filter: String,
    server: String,
    tables: HashMap<String, TableState>,
    marked: HashSet<String>,
    history: bool,
    unfinished: bool,
    event_group: &'static str,
    all_problems: bool,
    locate: Locate,
    traffic: traffic::Traffic,
    files: FilesState,
    file: Option<(String, Value)>,
    console: Console,
    tailnet: tailnet::TailnetState,
    workflow: workflow::Editor,
    #[cfg(target_os = "macos")]
    manual: webview::Manual,
    /// Where the manual is drawn in this frame, if it is.
    manual_rect: Option<egui::Rect>,
    settings: settings::Editor,
    maps: HashMap<&'static str, network::MapState>,
    /// When the last measure of the links ended, and whether one goes on: the links do not tell.
    measured: Option<Instant>,
    measuring: bool,
    theme: Theme,
    toasts: Vec<Toast>,
    dialog: Option<Dialog>,
    acts: Vec<Act>,
    /// The number of the last block of content asked for, and of the last entry of the console.
    serial: u64,
    focus_filter: bool,
    title: String,
}

/// Open the window, and keep it until it is closed.
pub fn run(dashboard: Arc<Dashboard>) -> Result<()> {
    let icon = egui_extras::image::load_svg_bytes_with_size(
        // the Dock of macOS shows it as it is, and the window of X11 too
        include_bytes!("../../assets/icons/app.svg"),
        egui::SizeHint::Size {
            width: 512,
            height: 512,
            maintain_aspect_ratio: true,
        },
        &Default::default(),
    )
    .ok()
    .map(|image| egui::IconData {
        width: image.resolution()[0] as u32,
        height: image.resolution()[1] as u32,
        rgba: image.as_raw().to_vec(),
    });
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("capio-tools")
        .with_app_id("capio-tools")
        .with_inner_size([1280.0, 800.0])
        .with_min_inner_size([480.0, 360.0]);
    if let Some(icon) = icon {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        "capio-tools",
        options,
        Box::new(move |creation| {
            egui_extras::install_image_loaders(&creation.egui_ctx);
            Ok(Box::new(App::new(dashboard, creation.egui_ctx.clone())))
        }),
    )
    .map_err(|error| anyhow::anyhow!("the window cannot open: {error}"))
}

impl App {
    fn new(dash: Arc<Dashboard>, ctx: egui::Context) -> App {
        let (tx, rx) = channel();
        let woken = ctx.clone();
        dash.on_change(move || woken.request_repaint());
        let theme = match store::read("theme").as_deref().map(str::trim) {
            Some("light") => Theme::Light,
            Some("dark") => Theme::Dark,
            _ => Theme::System,
        };
        let mut app = App {
            traffic: traffic::Traffic::default(),
            dash,
            tx,
            rx,
            ctx,
            live: Live::default(),
            view: View::Overview,
            detail: None,
            filter: String::new(),
            server: String::new(),
            tables: HashMap::new(),
            marked: HashSet::new(),
            history: false,
            unfinished: false,
            event_group: "",
            all_problems: false,
            locate: Locate::default(),
            files: FilesState::default(),
            file: None,
            console: Console {
                node: String::new(),
                request: "INFO".into(),
                args: String::new(),
                log: Vec::new(),
                busy: false,
            },
            tailnet: tailnet::TailnetState::default(),
            workflow: workflow::Editor::begin(),
            #[cfg(target_os = "macos")]
            manual: webview::Manual::default(),
            manual_rect: None,
            settings: settings::Editor::default(),
            maps: HashMap::new(),
            measured: None,
            measuring: false,
            theme,
            toasts: Vec::new(),
            dialog: None,
            acts: Vec::new(),
            serial: 0,
            focus_filter: false,
            title: String::new(),
        };
        app.apply_theme();
        app.traffic.load(&app.dash.traffic());
        app.workflow.check();
        app
    }

    fn table(&mut self, name: &str) -> &mut TableState {
        self.tables.entry(name.to_string()).or_default()
    }

    /// Another choice of rows starts at the first page.
    fn first_pages(&mut self) {
        self.tables.values_mut().for_each(|state| state.page = 1);
    }

    fn say(&mut self, text: impl Into<String>, ok: bool) {
        let shown = if ok { 6 } else { 15 };
        self.toasts.push(Toast {
            text: text.into(),
            ok,
            until: Instant::now() + Duration::from_secs(shown),
        });
        if self.toasts.len() > 4 {
            self.toasts.remove(0);
        }
    }

    /// Run `work` in a thread, and send what it gives back to the window.
    fn spawn(&self, work: impl FnOnce(&Dashboard) -> Msg + Send + 'static) {
        let (dash, tx, ctx) = (self.dash.clone(), self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(work(&dash));
            ctx.request_repaint();
        });
    }

    fn apply_theme(&self) {
        style::install(&self.ctx);
        self.ctx.set_theme(match self.theme {
            Theme::System => egui::ThemePreference::System,
            Theme::Light => egui::ThemePreference::Light,
            Theme::Dark => egui::ThemePreference::Dark,
        });
    }

    // ---- what the dashboard sends

    fn receive(&mut self) {
        let changes = self.dash.changes(self.live.revision);
        if changes.revision != self.live.revision {
            self.live.revision = changes.revision;
            let sections: HashMap<_, _> = changes.sections.into_iter().collect();
            if self.live.paused {
                self.live.waiting.extend(sections);
            } else {
                self.live.offset = changes.now_ms - crate::format::now_ms();
                if let Some(servers) = sections.get("servers") {
                    self.traffic.record(servers);
                }
                self.live.sections.extend(sections);
                let waits: HashSet<String> = self
                    .live
                    .sections
                    .get("blocked")
                    .and_then(|b| b.as_array())
                    .map(|rows| rows.iter().map(monitor::wait_key).collect())
                    .unwrap_or_default();
                self.marked.retain(|key| waits.contains(key));
            }
        }
        while let Ok(msg) = self.rx.try_recv() {
            self.handle(msg);
        }
        self.follow_connection();
    }

    /// Which data is late. The dashboard tells how old it may be, from how often each server really
    /// answers. What was late counts as live again only after it was on time for a while.
    fn judge(&mut self) {
        const LIVE_AFTER: i64 = 10_000;
        if self.live.paused {
            return;
        }
        let now = crate::format::now_ms();
        let interval = self.dash.facts().interval;
        let mut all: Vec<(String, i64, i64)> = Vec::new();
        if let Some(status) = self.live.sections.get("status")
            && let Some(taken) = status["taken_ms"].as_i64()
        {
            all.push((String::new(), taken, status.i("late_after_ms")));
        }
        if let Some(servers) = self.live.sections.get("servers").and_then(|s| s.as_array()) {
            for s in servers.iter().filter(|s| s.has("info")) {
                if let Some(answered) = s["answered_ms"].as_i64() {
                    all.push((s.s("node").into(), answered, s.i("late_after_ms")));
                }
            }
        }
        let names: HashSet<&String> = all.iter().map(|(name, ..)| name).collect();
        self.live.late.retain(|name, _| names.contains(name));
        for (name, at, allowed) in &all {
            let it = self.live.late.entry(name.clone()).or_default();
            let allowed = if *allowed > 0 {
                *allowed
            } else {
                10_000.max((interval * 3000.0) as i64)
            };
            if now + self.live.offset - at > allowed {
                *it = Late {
                    late: true,
                    since: now,
                };
            } else if it.late && now - it.since > LIVE_AFTER {
                it.late = false;
            }
        }
    }

    fn look(&self) -> Look {
        let now = if self.live.paused {
            self.live.paused_at
        } else {
            crate::format::now_ms()
        };
        Look {
            sections: self.live.sections.clone(),
            now: now + self.live.offset,
            late: (self.live.late.iter())
                .filter(|(_, late)| late.late)
                .map(|(name, _)| name.clone())
                .collect(),
            dash: self.dash.clone(),
        }
    }

    fn handle(&mut self, msg: Msg) {
        match msg {
            Msg::Outcomes(outcomes) => self.tell(outcomes),
            Msg::Config(node, result) => {
                if let Some(Dialog::Config {
                    node: shown,
                    result: slot,
                    ..
                }) = &mut self.dialog
                    && *shown == node
                {
                    *slot = Some(result.map(|values| {
                        let mut rows: Vec<(String, String)> = (values.as_object().into_iter())
                            .flatten()
                            .map(|(key, value)| {
                                let text = match value {
                                    Value::String(text) => text.clone(),
                                    other => other.to_string(),
                                };
                                (key.clone(), text)
                            })
                            .collect();
                        rows.sort();
                        rows
                    }));
                }
            }
            Msg::Content(token, result) => {
                if let Some(Dialog::Content(view)) = &mut self.dialog
                    && view.token == token
                {
                    view.loaded(result);
                }
            }
            Msg::Tailnet(result) => self.tailnet.read(result),
            Msg::TailnetChanged(result, deleted) => {
                self.tailnet.busy = false;
                match result {
                    Ok((_, Some(key))) => self.dialog = Some(Dialog::Key(key)),
                    Ok((done, None)) => self.say(format!("{done}."), true),
                    Err(error) => self.say(error, false),
                }
                if deleted && matches!(self.detail, Some(Detail::Machine(_))) {
                    self.detail = None;
                }
                self.tailnet.at = None;
            }
            // a connection that was given up on
            Msg::Connected(_) if self.locate.phase != Phase::Reading => {}
            Msg::Connected(Ok(_)) => {
                self.locate.phase = Phase::Waiting(Instant::now());
            }
            Msg::Connected(Err(error)) => {
                self.locate.phase = Phase::Idle;
                self.locate.error = error;
            }
            Msg::Console(id, result, took) => {
                self.console.busy = false;
                if let Some(entry) = self.console.log.iter_mut().find(|e| e.id == id) {
                    entry.result = Some(result);
                    entry.took = took;
                }
            }
            Msg::Options(result) => self.settings.loaded(result),
        }
    }

    fn tell(&mut self, outcomes: Vec<Outcome>) {
        let (done, failed): (Vec<_>, Vec<_>) = outcomes.into_iter().partition(|o| o.ok);
        if done.len() > 3 {
            self.say(format!("{} done.", done.len()), true);
        } else {
            done.into_iter().for_each(|o| self.say(o.text, true));
        }
        failed
            .into_iter()
            .take(3)
            .for_each(|o| self.say(o.text, false));
    }

    // ---- the actions

    fn act(&mut self, act: Act) {
        match act {
            Act::Open(detail) => self.detail = Some(detail),
            Act::CloseDetail => self.detail = None,
            Act::Go(view) => self.go(view),
            Act::GoServer(view, server) => {
                (self.server, self.filter, self.files.within) = (server, String::new(), None);
                self.first_pages();
                self.go(view);
            }
            Act::Release(waits) => {
                let look = self.look();
                let found: Vec<&Value> = (waits.iter())
                    .filter_map(|(node, id)| look.find_wait(node, *id))
                    .collect();
                if found.is_empty() {
                    return self.say("The app is no longer blocked.", false);
                }
                let text = if found.len() == 1 {
                    format!("The server answers it now: {}.", found[0].s("effect"))
                } else {
                    "The server answers each app now, as if there were nothing to wait for. An \
                     open or a stat fails, and a read ends as at the end of the file."
                        .into()
                };
                let items = (found.iter())
                    .map(|w| {
                        let what = if w.s("path").is_empty() {
                            w.s("name")
                        } else {
                            w.s("path")
                        };
                        format!(
                            "{} on {}, in {} of {what}",
                            w.s("who"),
                            w.s("node"),
                            w.s("request")
                        )
                    })
                    .collect();
                let waits = (found.iter())
                    .map(|w| {
                        (
                            w.s("node").to_string(),
                            w["id"].as_u64().unwrap_or_default(),
                        )
                    })
                    .collect();
                self.dialog = Some(Dialog::Confirm {
                    title: format!("Release {}?", count(found.len(), "blocked app")),
                    items,
                    text,
                    action: "Release".into(),
                    then: Pending::Release(waits),
                });
            }
            Act::Commit(files) => {
                let look = self.look();
                let paths: HashSet<&str> = files.iter().map(|(_, path)| path.as_str()).collect();
                let blocked = look.list("blocked").iter();
                let waits = blocked.filter(|w| paths.contains(w.s("path"))).count();
                let waiting = if waits > 0 {
                    format!("{} waiting for it.", count(waits, "app"))
                } else {
                    "No app waits for it.".into()
                };
                self.dialog = Some(Dialog::Confirm {
                    title: format!("Commit {}?", count(files.len(), "file")),
                    items: files.iter().map(|(n, p)| format!("{p} on {n}")).collect(),
                    text: format!(
                        "Readers then take it as complete, with what it holds now, even if an app \
                         is still writing it. {waiting}"
                    ),
                    action: "Commit".into(),
                    then: Pending::Commit(files),
                });
            }
            Act::Measure(links) => match self.dash.measure(links) {
                Ok(()) => {}
                Err(error) => self.say(error, false),
            },
            Act::Config(node) => {
                self.dialog = Some(Dialog::Config {
                    node: node.clone(),
                    result: None,
                    filter: String::new(),
                });
                self.spawn(move |dash| {
                    let result = dash.config(&node);
                    Msg::Config(node, result)
                });
            }
            Act::Content(node, path) => self.show_content(node, path),
            Act::Locate => {
                self.locate.error.clear();
                self.guess();
                self.locate.focus = true;
                if self.look().list("servers").is_empty() {
                    // the Overview asks for the configuration itself: no dialog to say it again
                    self.locate.asking = true;
                    self.go(View::Overview);
                } else {
                    self.dialog = Some(Dialog::Locate);
                }
            }
            Act::Pause => {
                self.live.paused = !self.live.paused;
                if self.live.paused {
                    self.live.paused_at = crate::format::now_ms();
                } else {
                    let waiting = std::mem::take(&mut self.live.waiting);
                    self.live.sections.extend(waiting);
                    self.traffic.load(&self.dash.traffic()); // what the window missed
                }
            }
            Act::Help => self.dialog = Some(Dialog::Help),
            Act::Manual(place) => {
                // in the window on macOS, in the browser elsewhere
                #[cfg(target_os = "macos")]
                {
                    self.manual.go(&place);
                    self.go(View::Manual);
                }
                #[cfg(not(target_os = "macos"))]
                if let Err(error) = docs::open(&place) {
                    self.say(error, false);
                }
            }
            Act::Browse(address) => docs::browse(&address),
            Act::Traffic(node) => self.traffic.of = node,
            Act::Files { grouped, within } => {
                if within.is_some() {
                    self.filter.clear(); // it chose the directory, not its files
                }
                self.files = FilesState {
                    grouped,
                    within,
                    ..Default::default()
                };
                let size = self.table("files").size;
                *self.table("files") = TableState {
                    size,
                    ..Default::default()
                };
            }
            Act::Tailnet(asked) => {
                let look = self.look();
                match tailnet::ask(&look, &self.tailnet, asked) {
                    Some(ask) => self.tailnet.ask = Some(ask),
                    None => self.say("It is not in the tailnet any more.", false),
                }
            }
            Act::EditRule(id) => self.workflow.edit_rule(id),
        }
    }

    fn go(&mut self, view: View) {
        if self.view != view {
            self.view = view;
            self.detail = None;
        }
        if view == View::Configuration {
            self.load_options();
        }
    }

    fn load_options(&mut self) {
        if self.settings.wants_options() {
            self.spawn(|_| {
                Msg::Options(crate::configuration::options().map_err(|e| e.to_string()))
            });
        }
    }

    fn confirmed(&mut self, then: Pending) {
        match then {
            Pending::Release(waits) => {
                self.spawn(move |dash| Msg::Outcomes(dash.release(&waits)));
            }
            Pending::Commit(files) => {
                self.spawn(move |dash| Msg::Outcomes(dash.commit(&files)));
            }
            Pending::Console(node, request, args) => self.send_request(node, request, args, true),
            Pending::NewWorkflow => {
                self.workflow = workflow::Editor::blank();
                self.workflow.check();
            }
            Pending::NewSettings => {
                self.settings.clear();
            }
        }
    }

    fn send_request(&mut self, node: String, request: String, args: String, confirmed: bool) {
        self.serial += 1;
        let id = self.serial;
        let asked = format!("{node} {request} {args}").trim().to_string();
        let ms = crate::format::now_ms() + self.live.offset;
        self.console.log.insert(
            0,
            Entry {
                id,
                asked,
                ms,
                took: 0,
                result: None,
                raw: false,
            },
        );
        self.console.log.truncate(50);
        self.console.busy = true;
        self.spawn(move |dash| {
            let begun = Instant::now();
            let result = dash.request(&node, &request, &args, confirmed);
            Msg::Console(id, result, begun.elapsed().as_millis())
        });
    }

    fn show_content(&mut self, node: String, path: String) {
        // the home of a file has all of it, the others the parts they used
        let file = self.dash.file(&node, &path, None);
        let look = self.look();
        let home = file.s("home");
        let node = if file.b("memory")
            && home != node
            && look.live().iter().any(|s| s.s("node") == home)
        {
            home.to_string()
        } else {
            node
        };
        self.dialog = Some(Dialog::Content(ContentView {
            node,
            path,
            token: 0,
            block: None,
            status: "Loading…".into(),
            plain: false,
            jump: String::new(),
        }));
        self.load_block(0);
    }

    fn load_block(&mut self, to: u64) {
        self.serial += 1;
        let token = self.serial;
        let Some(Dialog::Content(view)) = &mut self.dialog else {
            return;
        };
        view.token = token;
        view.status = "Loading…".into();
        let (node, path) = (view.node.clone(), view.path.clone());
        self.spawn(move |dash| Msg::Content(token, dash.content(&node, &path, to)));
    }

    fn guess(&mut self) {
        if self.locate.guessed {
            return;
        }
        self.locate.guessed = true;
        if self.locate.config.is_empty()
            && let Some(found) = crate::paths::guess()
        {
            self.locate.config = found.to_string_lossy().into_owned();
        }
    }

    /// Connect to the servers of the configuration: the dialog, or the Overview where it was asked
    /// for, shows how far it is.
    fn connect(&mut self) {
        if self.locate.phase != Phase::Idle {
            return;
        }
        self.locate.phase = Phase::Reading;
        self.locate.error.clear();
        self.locate.paths.clear();
        self.locate.log.clear();
        self.live.paused = false; // what it connects to is to be seen
        self.locate.asking = false;
        let config = self.locate.config.clone();
        self.spawn(move |dash| Msg::Connected(dash.connect(&config)));
    }

    /// The end of a connection: the dialog closes when a server answers, or when the monitor is in
    /// the tailnet of the servers, however long that takes.
    fn follow_connection(&mut self) {
        if !matches!(self.locate.phase, Phase::Waiting(_)) {
            return;
        }
        let look = self.look();
        let live = look.live().len();
        let tailnet = &look.get("status")["tailnet"];
        // in the tailnet, the monitor is connected: the servers show when their machines are online
        let said = if live > 0 {
            format!("Connected to {}.", count(live, "server"))
        } else if tailnet.s("state") == "joined" {
            format!(
                "In the tailnet as {}: no server is online yet.",
                tailnet.s("name")
            )
        } else {
            return;
        };
        self.locate.phase = Phase::Idle;
        if matches!(self.dialog, Some(Dialog::Locate)) {
            self.dialog = None;
        }
        self.say(said, true);
    }

    /// The dialog of the system, then the connection.
    fn pick_config(&mut self) {
        let mut dialog = rfd::FileDialog::new()
            .set_title("Open a configuration")
            .add_filter("CAPIO configuration (YAML)", &["yaml", "yml"])
            .add_filter("All files", &["*"]);
        let near = std::path::Path::new(&self.locate.config);
        if let Some(folder) = near.parent().filter(|folder| folder.is_dir()) {
            dialog = dialog.set_directory(folder);
        }
        if let Some(path) = dialog.pick_file() {
            self.locate.config = path.to_string_lossy().into_owned();
            self.connect();
        }
    }

    // ---- the keys

    fn keys(&mut self, ctx: &egui::Context) {
        let typing = ctx.egui_wants_keyboard_input();
        let pressed = |key| ctx.input(|i| i.key_pressed(key) && i.modifiers.is_none());
        if pressed(K::Escape) {
            if self.dialog.is_some() || self.workflow.editing() || self.tailnet.ask.is_some() {
                return; // the dialog closes itself
            }
            if self.detail.is_some() {
                self.detail = None;
            }
            return;
        }
        if typing || self.dialog.is_some() || self.workflow.editing() {
            return;
        }
        let typed: String = ctx.input(|i| {
            i.events
                .iter()
                .filter_map(|event| match event {
                    egui::Event::Text(text) => Some(text.clone()),
                    _ => None,
                })
                .collect()
        });
        let tool = self.view.tool().is_some();
        for c in typed.chars() {
            match c {
                '?' => self.acts.push(Act::Help),
                '/' => self.focus_filter = true,
                '1'..='9' if !tool => {
                    let views = self.views();
                    if let Some((view, _)) = views.get(c as usize - '1' as usize) {
                        self.acts.push(Act::Go(*view));
                    }
                }
                'm' if !tool => self.acts.push(Act::Measure(Vec::new())),
                'p' if !tool => self.acts.push(Act::Pause),
                'o' if !tool => self.acts.push(Act::Locate),
                _ => {}
            }
        }
    }

    /// The views of the monitor that there are: the tailnet is one with --headscale.
    fn views(&self) -> Vec<(View, &'static str)> {
        let tailnet = self.dash.facts().tailnet.is_some();
        MONITOR
            .into_iter()
            .filter(|(view, _)| *view != View::Tailnet || tailnet)
            .collect()
    }

    // ---- the frame

    /// The side bar: where the window is connected, and all the places.
    fn sidebar(&mut self, ui: &mut Ui, look: &Look) {
        let p = style::of(ui);
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            ui.add(
                egui::Image::new(egui::include_image!("../../assets/icons/icon.svg"))
                    .fit_to_exact_size(egui::vec2(24.0, 24.0)),
            );
            ui.label(
                RichText::new("capio-tools")
                    .font(style::title(15.0))
                    .color(p.strong),
            );
        });
        ui.add_space(14.0);
        self.connection(ui, look);
        let count = |n: usize, tint: Color32| (n > 0).then(|| (fmt::thousands(n as u64), tint));
        let warn = fmt::tone(ui, Tone::Warn);
        let files: usize = look
            .list("servers")
            .iter()
            .map(|s| s.i("files") as usize)
            .sum();
        style::nav_section(ui, "Monitor");
        for (view, _) in self.views() {
            let n = match view {
                View::Apps => count(look.list("apps").len(), p.weak),
                View::Files => count(files, p.weak),
                View::Blocked => count(look.list("blocked").len(), warn),
                _ => None,
            };
            let (name, _) = view.heading();
            if style::nav_item(ui, view.icon(), name, n, self.view == view).clicked() {
                self.acts.push(Act::Go(view));
            }
        }
        style::nav_section(ui, "Editors");
        for view in [View::CapioCl, View::Configuration] {
            let name = if view == View::Configuration {
                "Configuration"
            } else {
                "CAPIO-CL"
            };
            if style::nav_item(ui, view.icon(), name, None, self.view == view).clicked() {
                self.acts.push(Act::Go(view));
            }
        }
        style::nav_section(ui, "Help");
        if style::nav_item(
            ui,
            View::Docs.icon(),
            "Documentation",
            None,
            // the manual opens from the documentation
            matches!(self.view, View::Docs | View::Manual),
        )
        .clicked()
        {
            self.acts.push(Act::Go(View::Docs));
        }
        if style::nav_item(ui, "⌘", "Shortcuts", None, false).clicked() {
            self.acts.push(Act::Help);
        }
        // at the bottom, or after the rest when the window is short
        ui.add_space((ui.available_height() - 72.0).max(12.0));
        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                ui.spacing_mut().item_spacing.x = 2.0;
                for (theme, icon, name) in [
                    (Theme::System, "◑", "Follow the system"),
                    (Theme::Light, "☀", "Light"),
                    (Theme::Dark, "🌙", "Dark"),
                ] {
                    let chosen = self.theme == theme;
                    let button =
                        egui::Button::selectable(chosen, icon).min_size(egui::vec2(32.0, 24.0));
                    if ui.add(button).on_hover_text(name).clicked() && !chosen {
                        self.theme = theme;
                        store::write("theme", theme.name());
                        self.apply_theme();
                    }
                }
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.add_space(12.0);
                ui.label(
                    RichText::new(format!("capio-tools {}", env!("CARGO_PKG_VERSION")))
                        .small()
                        .color(p.weak),
                );
            });
            ui.add_space(12.0);
        });
    }

    /// The workflow that the window watches, and how fresh what it shows is.
    fn connection(&mut self, ui: &mut Ui, look: &Look) {
        let p = style::of(ui);
        let workflows = fmt::strings(look.get("status").list("workflows"));
        let name = workflows
            .into_iter()
            .filter(|w| !w.is_empty())
            .collect::<Vec<_>>()
            .join(", ");
        let live = look.live().len();
        egui::Frame::new()
            .fill(p.card)
            .stroke(egui::Stroke::new(1.0, p.line))
            .corner_radius(8)
            .inner_margin(egui::Margin::same(10))
            .outer_margin(egui::Margin::symmetric(4, 0))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let tailnet = &look.get("status")["tailnet"];
                if live == 0 && self.locate.phase != Phase::Idle {
                    ui.horizontal(|ui| {
                        ui.add(egui::Spinner::new().size(13.0).color(fmt::accent(ui)));
                        ui.label(
                            RichText::new("Connecting…")
                                .font(style::title(13.5))
                                .color(p.strong),
                        );
                    });
                    let file = std::path::Path::new(&self.locate.config)
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    ui.label(RichText::new(clean(&file)).small().color(p.weak));
                    return;
                }
                if live == 0 && tailnet.s("state") == "joined" {
                    // connected all the same: the servers show when their machines are online
                    ui.label(
                        RichText::new("In the tailnet")
                            .font(style::title(13.5))
                            .color(p.strong),
                    );
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 5.0;
                        ui.label(RichText::new("●").small().color(fmt::tone(ui, Tone::Good)));
                        ui.label(
                            RichText::new(format!("as {}", tailnet.s("name")))
                                .small()
                                .color(p.weak),
                        );
                    });
                    ui.label(
                        RichText::new("No server is online yet.")
                            .small()
                            .color(p.weak),
                    );
                    ui.add_space(4.0);
                    if ui
                        .small_button("Connect…")
                        .on_hover_text("Servers of another configuration (o)")
                        .clicked()
                    {
                        self.acts.push(Act::Locate);
                    }
                    return;
                }
                if live == 0 {
                    ui.label(
                        RichText::new("Not connected")
                            .font(style::title(13.5))
                            .color(p.strong),
                    );
                    ui.label(
                        RichText::new("No CAPIO server found yet.")
                            .small()
                            .color(p.weak),
                    );
                    ui.add_space(6.0);
                    let connect = fmt::main_button(ui, "Connect…")
                        .min_size(egui::vec2(ui.available_width(), 28.0));
                    if ui
                        .add(connect)
                        .on_hover_text("Find the servers of a configuration (o)")
                        .clicked()
                    {
                        self.acts.push(Act::Locate);
                    }
                    return;
                }
                let title = if name.is_empty() {
                    "Workflow".to_string()
                } else {
                    clean(&name)
                };
                ui.label(
                    RichText::new(title)
                        .font(style::title(13.5))
                        .color(p.strong),
                );
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    let (tone, state, tip) = self.freshness(look);
                    ui.label(RichText::new("●").small().color(fmt::tone(ui, tone)));
                    ui.label(
                        RichText::new(format!("{state} · {}", fmt::count(live, "server")))
                            .small()
                            .color(p.weak),
                    )
                    .on_hover_text(tip);
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let pause = if self.live.paused {
                        "▶ Resume"
                    } else {
                        "⏸ Pause"
                    };
                    if ui
                        .small_button(pause)
                        .on_hover_text("Freeze the window (p)")
                        .clicked()
                    {
                        self.acts.push(Act::Pause);
                    }
                    if ui
                        .small_button("Connect…")
                        .on_hover_text("Servers of another configuration (o)")
                        .clicked()
                    {
                        self.acts.push(Act::Locate);
                    }
                });
            });
    }

    /// How fresh the data is: its tone, a word, and the whole story.
    fn freshness(&self, look: &Look) -> (Tone, &'static str, String) {
        let taken = look.get("status")["taken_ms"].as_i64();
        let age = match taken {
            Some(taken) => format!("Last update {} ago", look.since(taken)),
            None => "No data yet".into(),
        };
        let late: Vec<String> = (look.list("servers").iter())
            .map(|s| s.s("node").to_string())
            .filter(|node| look.is_late(node))
            .collect();
        if self.live.paused {
            (Tone::Off, "Paused", age)
        } else if look.is_late("") {
            (Tone::Warn, "Late", age)
        } else if !late.is_empty() {
            (
                Tone::Warn,
                "Live",
                format!("{age}. Late: {}", late.join(", ")),
            )
        } else {
            (Tone::Good, "Live", age)
        }
    }

    /// The title of the page, and its actions.
    fn header(&mut self, ui: &mut Ui, look: &Look) {
        let (title, about) = self.view.heading();
        let monitor = self.view.tool().is_none();
        let measuring = !look.get("status")["measuring"].is_null();
        if self.measuring && !measuring {
            self.measured = Some(Instant::now());
        }
        self.measuring = measuring;
        // the Network view has a panel of its own for the measure
        let measure = self.view == View::Overview && !look.live().is_empty();
        let mut acts = Vec::new();
        style::header(ui, title, about, |ui| {
            if measure {
                let button = fmt::main_button(ui, "⏱  Measure links");
                if ui
                    .add_enabled(!measuring, button)
                    .on_hover_text(
                        "The latency from this monitor to the servers, and the latency and \
                         bandwidth between them (m)",
                    )
                    .clicked()
                {
                    acts.push(Act::Measure(Vec::new()));
                }
            }
        });
        self.acts.extend(acts);
        let shown_here = self.view == View::Network;
        if monitor
            && !shown_here
            && let Some(m) = look.get("status").get("measuring").filter(|m| !m.is_null())
        {
            let (done, total) = (m.i("done"), m.i("total").max(1));
            let mut text = format!("Measuring links: {done} of {total}");
            if let Some(link) = m["link"].as_array() {
                let names = fmt::strings(link);
                text += &format!(", {}", names.join(" → "));
            }
            ui.add(egui::ProgressBar::new(done as f32 / total as f32).text(text));
            ui.add_space(10.0);
        }
    }

    fn dialogs(&mut self, ctx: &egui::Context, look: &Look) {
        let Some(mut dialog) = self.dialog.take() else {
            return;
        };
        let mut open = true;
        let mut then = None;
        let mut load = None;
        let modal = egui::Modal::new(egui::Id::unique("dialog")).show(ctx, |ui| {
            if matches!(dialog, Dialog::Content(_)) {
                // the content of a file wants the room of the window
                let room = ctx.content_rect().width() - 80.0;
                ui.set_width(room.clamp(480.0, 1500.0));
            } else {
                ui.set_max_width(720.0);
            }
            match &mut dialog {
                Dialog::Confirm {
                    title,
                    items,
                    text,
                    action,
                    ..
                } => {
                    ui.heading(title.as_str());
                    for item in items.iter().take(20) {
                        ui.label(format!("• {}", clean(item)));
                    }
                    if items.len() > 20 {
                        ui.label(format!("and {} more", items.len() - 20));
                    }
                    ui.label(text.as_str());
                    ui.separator();
                    ui.horizontal(|ui| {
                        if ui.add(fmt::danger(action)).clicked() {
                            then = Some(());
                            open = false;
                        }
                        if ui.button("Cancel").clicked() {
                            open = false;
                        }
                    });
                }
                Dialog::Config {
                    node,
                    result,
                    filter,
                } => {
                    ui.heading(format!("{} configuration", clean(node)));
                    match result {
                        None => drop(ui.label(quiet("Loading…"))),
                        Some(Err(error)) => fmt::notice(ui, Tone::Bad, error),
                        Some(Ok(rows)) => {
                            ui.label(quiet("Running configuration, secrets hidden."));
                            ui.add(egui::TextEdit::singleline(filter).hint_text("Filter options"));
                            let words = filter.to_lowercase();
                            egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                                egui::Grid::new("config").striped(true).show(ui, |ui| {
                                    for (key, value) in rows.iter() {
                                        if !key.to_lowercase().contains(&words) {
                                            continue;
                                        }
                                        ui.label(RichText::new(key).monospace());
                                        if value.is_empty() {
                                            ui.label(quiet("empty"));
                                        } else {
                                            ui.label(clean(value));
                                        }
                                        ui.end_row();
                                    }
                                });
                            });
                        }
                    }
                    if ui.button("Close").clicked() {
                        open = false;
                    }
                }
                Dialog::Content(view) => load = view.show(ui, &mut open),
                Dialog::Locate if self.locate.phase != Phase::Idle => {
                    ui.heading("Connect to the servers");
                    if monitor::connecting(self, ui) {
                        self.locate.phase = Phase::Idle;
                        open = false;
                    }
                }
                Dialog::Locate => {
                    ui.heading("Connect to the servers");
                    monitor::locate_form(self, ui);
                    if ui.button("Close").clicked() {
                        open = false;
                    }
                }
                Dialog::Key(key) => {
                    ui.heading("New join key");
                    ui.label("Shown only once. Copy it now.");
                    ui.label(RichText::new(key.as_str()).monospace().strong());
                    ui.label(quiet("Use it as capio.backend.config.tailnet.auth_key, or with:"));
                    let url = (self.dash.facts().tailnet.as_ref())
                        .map(|t| t.api.url().to_string())
                        .unwrap_or_default();
                    ui.code(format!("tailscale up --login-server {url} --auth-key …"));
                    ui.horizontal(|ui| {
                        if ui.add(fmt::main_button(ui, "Copy")).clicked() {
                            ui.ctx().copy_text(key.clone());
                        }
                        if ui.button("Close").clicked() {
                            open = false;
                        }
                    });
                }
                Dialog::Help => {
                    ui.heading("Help");
                    ui.label("Click a server, an app, a file or a link for its details.");
                    egui::Grid::new("keys").show(ui, |ui| {
                        let views = format!("1 – {}", self.views().len());
                        for (key, what) in [
                            (views.as_str(), "Switch view"),
                            ("/", "Filter rows"),
                            ("m", "Measure links"),
                            ("p", "Pause or resume"),
                            ("o", "Connect to the servers of a configuration"),
                            ("Esc", "Close details or dialog"),
                            ("?", "Help"),
                        ] {
                            ui.label(RichText::new(key).monospace().strong());
                            ui.label(what);
                            ui.end_row();
                        }
                    });
                    ui.add_space(6.0);
                    ui.label(RichText::new("Release and commit").strong());
                    ui.label(
                        "Release ends a wait now: an open or a stat fails, a read ends. Commit marks a \
                         file as complete and wakes its waiters. Both are for debugging.",
                    );
                    ui.label(quiet(format!("capio-tools {}", env!("CARGO_PKG_VERSION"))));
                    if ui.button("Close").clicked() {
                        open = false;
                    }
                }
            }
        });
        let _ = look;
        // a connection is given up on only with its button
        if modal.should_close() && self.locate.phase == Phase::Idle {
            open = false;
        }
        if open {
            self.dialog = Some(dialog);
            if let Some(to) = load {
                self.load_block(to);
            }
        } else if then.is_some()
            && let Dialog::Confirm { then: pending, .. } = dialog
        {
            self.confirmed(pending);
        }
    }

    fn toasts(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        self.toasts.retain(|toast| toast.until > now);
        if self.toasts.is_empty() {
            return;
        }
        let mut closed = None;
        egui::Area::new(egui::Id::unique("toasts"))
            .anchor(egui::Align2::RIGHT_BOTTOM, [-16.0, -16.0])
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                for (i, toast) in self.toasts.iter().enumerate() {
                    let tone = if toast.ok { Tone::Good } else { Tone::Bad };
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.set_max_width(420.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(clean(&toast.text)).color(fmt::tone(ui, tone)));
                            if ui.small_button("×").clicked() {
                                closed = Some(i);
                            }
                        });
                    });
                }
            });
        if let Some(i) = closed {
            self.toasts.remove(i);
        }
        ctx.request_repaint_after(Duration::from_millis(500));
    }

    fn update_title(&mut self, ctx: &egui::Context, look: &Look) {
        let blocked = look.list("blocked").len();
        let running = look.get("status").list("workflows").first();
        let name = match self.view.tool() {
            Some((title, _)) => title.to_string(),
            None => running
                .and_then(Value::as_str)
                .filter(|w| !w.is_empty())
                .unwrap_or("capio-tools")
                .to_string(),
        };
        let title = if blocked > 0 {
            format!("({blocked} blocked) {name}")
        } else {
            name
        };
        if title != self.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }
    }
}

impl ContentView {
    fn loaded(&mut self, result: Result<Block, String>) {
        match result {
            Ok(block) => {
                let kinds = block.kinds.len() as u64;
                let missing = block.kinds.chars().filter(|k| *k == 'm').count();
                let at = block.offset;
                let range = if kinds > 0 {
                    format!(
                        "Bytes {at} to {} of {} ({})",
                        at + kinds - 1,
                        block.size,
                        fmt::bytes(block.size as f64)
                    )
                } else {
                    "The file is empty".into()
                };
                let disk = if block.held == "disk" {
                    ", from its disk"
                } else {
                    ""
                };
                let mut status = format!("{range}, on {}{disk}.", self.node);
                if missing > 0 {
                    status += &format!(
                        " The server does not have {} of them yet: an app that writes keeps its \
                         last bytes until it has enough of them or closes the file.",
                        count(missing, "byte")
                    );
                }
                self.status = status;
                self.block = Some(block);
            }
            Err(error) => self.status = error,
        }
    }

    /// Show the block; the offset of another block to read, if one is asked for.
    fn show(&mut self, ui: &mut Ui, open: &mut bool) -> Option<u64> {
        let size = crate::content::BLOCK;
        let (at, total) = self
            .block
            .as_ref()
            .map_or((0, 0), |block| (block.offset, block.size));
        let last = total.saturating_sub(1) / size * size;
        let mut to = None;
        ui.horizontal(|ui| {
            ui.heading(clean(&self.path));
        });
        ui.horizontal(|ui| {
            if ui
                .add_enabled(at > 0, egui::Button::new("⏮"))
                .on_hover_text("First block")
                .clicked()
            {
                to = Some(0);
            }
            if ui
                .add_enabled(at > 0, egui::Button::new("◀"))
                .on_hover_text("Block before")
                .clicked()
            {
                to = Some(at.saturating_sub(size));
            }
            if ui
                .add_enabled(at < last, egui::Button::new("▶"))
                .on_hover_text("Next block")
                .clicked()
            {
                to = Some((at + size).min(last));
            }
            if ui
                .add_enabled(at < last, egui::Button::new("⏭"))
                .on_hover_text("Last block")
                .clicked()
            {
                to = Some(last);
            }
            let jump = ui.add(
                egui::TextEdit::singleline(&mut self.jump)
                    .hint_text("Go to byte")
                    .desired_width(90.0),
            );
            if jump.lost_focus()
                && ui.input(|i| i.key_pressed(K::Enter))
                && let Ok(byte) = self.jump.trim().parse::<u64>()
            {
                to = Some((byte / size * size).min(last));
            }
            if ui
                .button("Reload")
                .on_hover_text("Read the block again")
                .clicked()
            {
                to = Some(at);
            }
            let look = if self.plain {
                "Bytes and text"
            } else {
                "Text only"
            };
            if ui.button(look).clicked() {
                self.plain = !self.plain;
            }
            if ui.button("Close").clicked() {
                *open = false;
            }
        });
        ui.label(quiet(self.status.as_str()));
        if let Some(block) = &self.block {
            // as high as the window allows, whatever the block holds
            let height = (ui.ctx().content_rect().height() - 220.0).max(240.0);
            egui::ScrollArea::both()
                .max_height(height)
                .min_scrolled_height(height)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    content_block(ui, block, self.plain);
                });
        }
        to
    }
}

/// The bytes of a block in hexadecimal beside the text they make, or the text alone.
fn content_block(ui: &mut Ui, block: &Block, plain: bool) {
    let kinds: Vec<char> = block.kinds.chars().collect();
    let color = |ui: &Ui, kind: char| match kind {
        'b' => fmt::tone(ui, Tone::Warn),
        'c' => fmt::accent(ui),
        'm' => fmt::tone(ui, Tone::Off),
        _ => ui.visuals().text_color(),
    };
    if plain {
        let text: String = (block.glyphs.iter().zip(&kinds))
            .map(|(glyph, kind)| match (kind, glyph.as_str()) {
                ('c', "↵") => "\n".to_string(),
                ('c', "→") => "\t".to_string(),
                _ => glyph.clone(),
            })
            .collect();
        ui.label(RichText::new(text).monospace());
        return;
    }
    let width = 16;
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    for row in (0..kinds.len()).step_by(width) {
        let mut job = egui::text::LayoutJob::default();
        let weak = ui.visuals().weak_text_color();
        let offset = format!("{:08x}  ", block.offset + row as u64);
        job.append(&offset, 0.0, egui::TextFormat::simple(font.clone(), weak));
        let end = (row + width).min(kinds.len());
        for i in row..row + width {
            let (hex, of) = if i < end {
                (
                    format!("{} ", &block.hex[i * 2..i * 2 + 2]),
                    color(ui, kinds[i]),
                )
            } else {
                ("   ".to_string(), weak)
            };
            job.append(&hex, 0.0, egui::TextFormat::simple(font.clone(), of));
        }
        job.append(" ", 0.0, egui::TextFormat::simple(font.clone(), weak));
        for i in row..end {
            let glyph = if kinds[i] == 'r' {
                ""
            } else {
                block.glyphs[i].as_str()
            };
            job.append(
                glyph,
                0.0,
                egui::TextFormat::simple(font.clone(), color(ui, kinds[i])),
            );
        }
        ui.label(job);
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.receive();
        self.judge();
        self.keys(&ctx);
        if self.view == View::Tailnet {
            self.read_tailnet();
        }
        if self.view == View::Configuration {
            self.load_options();
        }
        let look = self.look();
        let p = style::of(ui);
        egui::Panel::left("side")
            .resizable(false)
            .exact_size(224.0)
            .frame(
                egui::Frame::new()
                    .fill(p.side)
                    .inner_margin(egui::Margin::symmetric(8, 0))
                    .stroke(egui::Stroke::new(1.0, p.line)),
            )
            .show(ui, |ui| self.sidebar(ui, &look));
        let drawer = self.view.tool().is_none() && self.detail.is_some();
        if drawer {
            egui::Panel::right("drawer")
                .resizable(true)
                .default_size(420.0)
                .min_size(320.0)
                .frame(
                    egui::Frame::new()
                        .fill(p.card)
                        .inner_margin(egui::Margin::same(18))
                        .stroke(egui::Stroke::new(1.0, p.line)),
                )
                .show(ui, |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| details::drawer(self, ui, &look));
                });
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(p.page))
            .show(ui, |ui| {
                if self.view == View::Manual {
                    self.manual_page(ui, &look);
                    return;
                }
                let id = format!("{:?}", self.view);
                egui::ScrollArea::vertical()
                    .id_salt(id)
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        egui::Frame::new()
                            .inner_margin(egui::Margin {
                                left: 28,
                                right: 28,
                                top: 24,
                                bottom: 28,
                            })
                            .show(ui, |ui| {
                                ui.set_max_width(ui.available_width().min(1400.0));
                                self.header(ui, &look);
                                match self.view {
                                    View::Docs => home::show(self, ui, &look),
                                    // drawn without the scroll of the other views
                                    View::Manual => {}
                                    View::CapioCl => workflow::show(self, ui),
                                    View::Configuration => settings::show(self, ui),
                                    View::Overview => monitor::overview(self, ui, &look),
                                    View::Apps => monitor::apps(self, ui, &look),
                                    View::Files => monitor::files(self, ui, &look),
                                    View::Blocked => monitor::blocked(self, ui, &look),
                                    View::Network => network::view(self, ui, &look),
                                    View::Events => monitor::events(self, ui, &look),
                                    View::Console => monitor::console(self, ui, &look),
                                    View::Tailnet => tailnet::view(self, ui, &look),
                                }
                            });
                    });
            });
        self.dialogs(&ctx, &look);
        workflow::entry_dialog(self, &ctx);
        tailnet::ask_dialog(self, &ctx, &look);
        // the manual is a view of the system over the window: under a dialog it would cover it
        let covered =
            self.dialog.is_some() || self.workflow.editing() || self.tailnet.ask.is_some();
        let rect = self.manual_rect.take().filter(|_| !covered);
        #[cfg(target_os = "macos")]
        {
            match rect {
                Some(rect) => self.manual.show(_frame, &ctx, rect),
                None => self.manual.hide(),
            }
            if !self.manual.error.is_empty() {
                let error = std::mem::take(&mut self.manual.error);
                self.say(error, false);
            }
        }
        #[cfg(not(target_os = "macos"))]
        let _ = rect;
        self.toasts(&ctx);
        for act in std::mem::take(&mut self.acts) {
            self.act(act);
        }
        self.update_title(&ctx, &look);
        self.workflow.tick();
        self.settings.tick();
        // the ages grow while nothing arrives
        ctx.request_repaint_after(Duration::from_secs(1));
    }
}

impl App {
    /// The page of the manual: its header, buttons to move in it, and the place the manual is drawn
    /// over, once the window is drawn.
    fn manual_page(&mut self, ui: &mut Ui, look: &Look) {
        egui::Frame::new()
            .inner_margin(egui::Margin {
                left: 28,
                right: 28,
                top: 24,
                bottom: 20,
            })
            .show(ui, |ui| {
                self.header(ui, look);
                #[cfg(target_os = "macos")]
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if ui.button("←  Back").clicked() {
                        self.manual.history(true);
                    }
                    if ui.button("Forward  →").clicked() {
                        self.manual.history(false);
                    }
                    if ui.button("Start page").clicked() {
                        self.manual.go(docs::FIRST);
                    }
                    if ui.button("Open in the browser  ↗").clicked()
                        && let Err(error) = docs::open(&self.manual.place())
                    {
                        self.say(error, false);
                    }
                });
                ui.add_space(12.0);
                let rect = ui.available_rect_before_wrap();
                ui.allocate_rect(rect, egui::Sense::hover());
                self.manual_rect = Some(rect);
            });
    }

    /// The machines and the keys come from Headscale, and only while the view is open.
    fn read_tailnet(&mut self) {
        if self.dash.facts().tailnet.is_none() || self.tailnet.reading {
            return;
        }
        if self
            .tailnet
            .at
            .is_some_and(|at| at.elapsed() < Duration::from_secs(10))
        {
            return;
        }
        self.tailnet.reading = true;
        self.spawn(|dash| Msg::Tailnet(dash.tailnet()));
    }

    fn change_tailnet(&mut self, machine: String, change: crate::headscale::Change, deleted: bool) {
        self.tailnet.busy = true;
        self.spawn(move |dash| {
            Msg::TailnetChanged(dash.change_tailnet(&machine, &change), deleted)
        });
    }
}
