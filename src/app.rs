//! The state of the interface: what it shows, and what the keys and the mouse do. Nothing here
//! draws or waits: the keys give commands for the poller, and its updates change the state.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::time::{Duration, Instant, SystemTime};

use ratatui::crossterm::event::{
    KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::layout::{Position, Rect};
use serde_json::Value;

use crate::console::{Console, LineEdit};
use crate::content::Content;
use crate::format;
use crate::locate::{Field, Locate};
use crate::map::MapState;
use crate::model::Waiter;
use crate::monitor::{Link, Snapshot};
use crate::poller::{Command, Origin, Run, Update};
use crate::protocol::Request;
use crate::table::{ListState, Table};
use crate::views;

/// The views of the interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Overview,
    Apps,
    Files,
    Blocked,
    Links,
    Events,
    Console,
}

impl Tab {
    pub const ALL: [Tab; 7] = [
        Tab::Overview,
        Tab::Apps,
        Tab::Files,
        Tab::Blocked,
        Tab::Links,
        Tab::Events,
        Tab::Console,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Tab::Overview => "Overview",
            Tab::Apps => "Apps",
            Tab::Files => "Files",
            Tab::Blocked => "Blocked",
            Tab::Links => "Links",
            Tab::Events => "Events",
            Tab::Console => "Console",
        }
    }

    fn index(self) -> usize {
        Tab::ALL.iter().position(|tab| *tab == self).unwrap_or(0)
    }
}

/// The lists: each keeps its own selection, order and scroll.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum List {
    Servers,
    Apps,
    History,
    Files,
    Blocked,
    Events,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventKind {
    ServerUp,
    ServerDown,
    Joined,
    Left,
    Blocked,
    Unblocked,
    Committed,
    /// Something the user did here.
    Action,
    Problem,
}

/// Something that happened between two refreshes.
#[derive(Clone, Debug)]
pub struct Event {
    pub number: u64,
    pub when: SystemTime,
    pub kind: EventKind,
    pub node: String,
    pub text: String,
}

/// What the keys type into, if anything.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Input {
    None,
    Filter,
    Console,
}

/// A change to the servers, waiting for the user to confirm it.
#[derive(Clone, Debug, PartialEq)]
pub struct Pending {
    pub title: String,
    /// What it changes, one line each.
    pub items: Vec<String>,
    pub consequence: String,
    /// What is being done, until the servers reply.
    pub going: String,
    pub runs: Vec<Run>,
}

/// A window over the view.
#[derive(Clone, Debug, PartialEq)]
pub enum Popup {
    Help,
    /// Everything about the selected row.
    Detail,
    /// The configuration of a server, once it arrives.
    Config {
        node: String,
        result: Option<Result<Value, String>>,
    },
    Confirm(Pending),
    /// What a file holds.
    Content(Content),
    /// Where CAPIO is, when no server runs here.
    Locate(Locate),
}

/// A short message about what just happened.
#[derive(Clone, Debug)]
pub struct Toast {
    pub text: String,
    pub ok: bool,
    /// It tells of something that is going on, and stays until there is more to say.
    pub busy: bool,
    since: Instant,
}

impl Toast {
    pub fn is_over(&self) -> bool {
        !self.busy && self.since.elapsed() > Duration::from_secs(if self.ok { 5 } else { 12 })
    }
}

/// The measure of the links that is going on.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Measuring {
    pub done: usize,
    pub total: usize,
    pub failed: usize,
    /// The link that is being measured.
    pub link: Option<(String, String)>,
    /// Whether the user asked for it: the first one starts by itself.
    asked: bool,
    /// Whether the user asked for another one meanwhile.
    again: bool,
}

/// The last measure of a link, and the round trips before it.
#[derive(Clone, Debug, Default)]
pub struct LinkRecord {
    pub link: Link,
    pub rtts: VecDeque<f64>,
}

/// Where things were drawn, for the mouse.
#[derive(Clone, Debug, Default)]
pub struct Hits {
    pub tabs: Vec<(Rect, Tab)>,
    pub columns: Vec<(Rect, usize)>,
    /// The rows of the list, one line each, and the first one shown.
    pub rows: Option<(Rect, usize)>,
    /// The numbers of each link on the map, and its position in `App::link`.
    pub links: Vec<(Rect, (usize, usize))>,
    /// The servers on the map.
    pub servers: Vec<(Rect, String)>,
    /// The cells of the matrix of the speeds: from, to.
    pub cells: Vec<(Rect, (String, String))>,
}

/// The state of the interface.
pub struct App {
    pub tab: Tab,
    pub snapshot: Snapshot,
    /// The servers that are gone, and since when.
    pub lost: BTreeMap<String, SystemTime>,
    /// Only this server is shown, if any.
    pub scope: Option<String>,
    pub filter: LineEdit,
    pub input: Input,
    pub popup: Option<Popup>,
    pub popup_scroll: usize,
    pub show_history: bool,
    /// The list of the current view.
    pub table: Table,
    lists: BTreeMap<List, ListState>,
    pub links: BTreeMap<(String, String), LinkRecord>,
    /// The selected link of the Links view: two of the live servers, the lower first.
    pub link: (usize, usize),
    pub measuring: Option<Measuring>,
    measured: bool,
    pub events: VecDeque<Event>,
    event_number: u64,
    pub console: Console,
    pub toast: Option<Toast>,
    /// The number of apps and of blocked apps at each refresh.
    pub series: VecDeque<(u64, u64)>,
    pub paused: bool,
    pub interval: Duration,
    pub probe_bytes: u64,
    /// Where the monitor connects, to say so while no server answers.
    pub endpoints: Vec<String>,
    /// Whether to ask where CAPIO is if there is nowhere to connect: once, and only when the
    /// command line says nothing.
    pub ask_where: bool,
    /// The arrows move in the matrix of the Overview, whose row is the selected server.
    pub in_matrix: bool,
    /// The server of its selected column, if one was.
    matrix_to: Option<String>,
    /// What the map of the network keeps.
    pub map: MapState,
    pub hits: Hits,
    pub quit: bool,
}

const MAX_EVENTS: usize = 2000;
const MAX_SERIES: usize = 300;
const MAX_RTTS: usize = 60;
/// The rows that Page Up and Page Down move by.
const PAGE: isize = 15;

/// The key of the row of a client or a waiter.
pub fn row_key(node: &str, id: impl std::fmt::Display) -> String {
    format!("{node}/{id}")
}

/// Where the producer of an awaited file stands.
#[derive(Clone, Debug, PartialEq)]
pub struct Producer {
    pub node: String,
    pub app: String,
    pub tid: i64,
    /// The file this app waits for itself, if it is blocked.
    pub waits_for: Option<String>,
}

/// Why an app waits: the apps that write what it waits for, one after the other.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Chain {
    pub producers: Vec<Producer>,
    /// The chain comes back to an app already in it: they wait for each other.
    pub deadlock: bool,
}

impl App {
    pub fn new(endpoints: Vec<String>, interval: Duration, probe_bytes: u64) -> App {
        let lists = BTreeMap::from([
            (List::Servers, ListState::sorted(0, false)),
            (List::Apps, ListState::sorted(0, false)),
            (List::History, ListState::sorted(4, true)),
            (List::Files, ListState::sorted(0, false)),
            (List::Blocked, ListState::sorted(0, true)),
            (
                List::Events,
                ListState {
                    follow: true,
                    ..ListState::sorted(0, true)
                },
            ),
        ]);
        App {
            tab: Tab::Overview,
            snapshot: Snapshot::default(),
            lost: BTreeMap::new(),
            scope: None,
            filter: LineEdit::default(),
            input: Input::None,
            popup: None,
            popup_scroll: 0,
            show_history: false,
            table: Table::default(),
            lists,
            links: BTreeMap::new(),
            link: (0, 1),
            measuring: None,
            measured: false,
            events: VecDeque::new(),
            event_number: 0,
            console: Console::default(),
            toast: None,
            series: VecDeque::new(),
            paused: false,
            interval,
            probe_bytes,
            endpoints,
            ask_where: false,
            in_matrix: false,
            matrix_to: None,
            map: MapState::default(),
            hits: Hits::default(),
            quit: false,
        }
    }

    // ---- what is shown

    /// The list of the current view, if it is one.
    pub fn list(&self) -> Option<List> {
        match self.tab {
            Tab::Overview => Some(List::Servers),
            Tab::Apps if self.show_history => Some(List::History),
            Tab::Apps => Some(List::Apps),
            Tab::Files => Some(List::Files),
            Tab::Blocked => Some(List::Blocked),
            Tab::Events => Some(List::Events),
            Tab::Links | Tab::Console => None,
        }
    }

    pub fn state(&self) -> Option<&ListState> {
        self.lists.get(&self.list()?)
    }

    /// Scroll the current list so that its selected row shows among `height` rows.
    pub fn scroll_list(&mut self, height: usize) {
        let rows = self.table.rows.len();
        self.with_list(|state, _| state.scroll(height, rows));
    }

    fn with_list(&mut self, change: impl FnOnce(&mut ListState, &Table)) {
        if let Some(list) = self.list()
            && let Some(state) = self.lists.get_mut(&list)
        {
            change(state, &self.table);
        }
    }

    /// The key of the selected row.
    pub fn selected(&self) -> Option<&str> {
        self.state()?.key.as_deref()
    }

    /// Build the list of the current view again: after a change of what it shows or how.
    pub fn rebuild(&mut self) {
        self.in_matrix &= self.live_nodes().len() > 1;
        let Some(list) = self.list() else {
            self.table = Table::default();
            let last = self.live_nodes().len().saturating_sub(1);
            if self.link.0 >= self.link.1 || self.link.1 > last {
                self.link = (0, 1);
            }
            return;
        };
        let mut table = views::table(self, list);
        table.filter(&self.filter.text());
        let state = self.lists.entry(list).or_default();
        table.sort(state.sort, state.descending);
        state.settle(&table.rows);
        self.table = table;
    }

    /// Whether the scope lets `node` show.
    pub fn in_scope(&self, node: &str) -> bool {
        self.scope.as_deref().is_none_or(|scope| scope == node)
    }

    /// The servers that answer.
    pub fn live_nodes(&self) -> Vec<String> {
        self.snapshot
            .servers
            .iter()
            .filter(|server| server.info.is_some())
            .map(|server| server.node.clone())
            .collect()
    }

    /// The servers of the rows and of the columns of the matrix: the ones that answer, as the list
    /// of the Overview orders them. A filter leaves its rows only.
    pub fn matrix_nodes(&self) -> (Vec<String>, Vec<String>) {
        let live = self.live_nodes();
        let keys = self.table.rows.iter().map(|row| &row.key);
        let rows: Vec<String> = keys.filter(|key| live.contains(key)).cloned().collect();
        let others = live.into_iter().filter(|node| !rows.contains(node));
        let columns = rows.iter().cloned().chain(others).collect();
        (rows, columns)
    }

    /// The selected cell of the matrix: from, to. They may be the same server.
    pub fn matrix_cell(&self) -> Option<(String, String)> {
        let (rows, columns) = self.matrix_nodes();
        let from = rows
            .into_iter()
            .find(|row| Some(row.as_str()) == self.selected())?;
        let to = self.matrix_to.as_ref().filter(|to| columns.contains(to));
        let to = to
            .or_else(|| columns.iter().find(|to| **to != from))?
            .clone();
        Some((from, to))
    }

    /// The other server beside the selected column, on its right or on its left.
    fn matrix_step(&mut self, right: bool) {
        let Some((from, to)) = self.matrix_cell() else {
            return;
        };
        let (_, columns) = self.matrix_nodes();
        let at = columns.iter().position(|node| *node == to).unwrap_or(0);
        let other = |node: &&String| **node != from;
        let next = match right {
            true => columns[at + 1..].iter().find(other),
            false => columns[..at].iter().rev().find(other),
        };
        self.matrix_to = Some(next.unwrap_or(&to).clone());
    }

    fn select_server(&mut self, node: &str) {
        if let Some(row) = self.table.rows.iter().position(|row| row.key == node) {
            self.with_list(|state, table| state.select(row, &table.rows));
        }
    }

    /// The apps that wait, on every server.
    pub fn waiters(&self) -> impl Iterator<Item = (&str, &Waiter)> {
        self.snapshot.servers.iter().flat_map(|server| {
            server
                .waiters
                .iter()
                .filter(|waiter| waiter.kind == "waiter" && !waiter.released)
                .map(|waiter| (server.node.as_str(), waiter))
        })
    }

    pub fn blocked(&self) -> usize {
        self.waiters().count()
    }

    /// The waiter of the row `key` of the Blocked view.
    pub fn waiter(&self, key: &str) -> Option<(&str, &Waiter)> {
        self.waiters()
            .find(|(node, waiter)| row_key(node, waiter.id) == key)
    }

    /// The clients that write `path`: server, app, thread.
    fn producers(&self, path: &str) -> Vec<(String, String, i64)> {
        let mut producers = Vec::new();
        for server in &self.snapshot.servers {
            for client in &server.clients {
                if client.produced.iter().any(|produced| produced == path) {
                    producers.push((server.node.clone(), client.app.clone(), client.tid));
                }
            }
        }
        producers
    }

    /// Why the client `client` of `node` waits for `path`: who writes it, and what that app waits for.
    pub fn chain(&self, node: &str, client: i64, path: &str) -> Chain {
        let mut chain = Chain::default();
        let mut seen = BTreeSet::from([(node.to_string(), client)]);
        let mut path = path.to_string();
        while let Some((node, app, tid)) = self.producers(&path).into_iter().next() {
            let waits_for = self
                .waiters()
                .find(|(on, waiter)| *on == node && waiter.client == tid)
                .and_then(|(_, waiter)| waiter.path().map(str::to_string));
            let known = !seen.insert((node.clone(), tid));
            chain.producers.push(Producer {
                node,
                app,
                tid,
                waits_for: waits_for.clone(),
            });
            if known {
                chain.deadlock = true;
                break;
            }
            match waits_for {
                Some(next) => path = next,
                None => break,
            }
        }
        chain
    }

    // ---- what the poller tells

    /// Apply an update of the poller: the command it leads to, if any.
    pub fn update(&mut self, update: Update) -> Option<Command> {
        let mut command = None;
        match update {
            Update::Snapshot(snapshot) => {
                if self.paused {
                    return None;
                }
                self.note_changes(&snapshot);
                self.snapshot = *snapshot;
                self.ask_or_stop_asking();
                let apps: usize = self.snapshot.servers.iter().map(|s| s.clients.len()).sum();
                self.series.push_back((apps as u64, self.blocked() as u64));
                if self.series.len() > MAX_SERIES {
                    self.series.pop_front();
                }
                // the first time, the latency alone: it is light, and the map needs it
                if !self.measured && self.live_nodes().len() > 1 {
                    self.measured = true;
                    command = Some(self.start_measure(3, 0, false));
                }
            }
            Update::Measuring {
                done,
                total,
                link,
                next,
            } => {
                let mut measuring = self.measuring.take().unwrap_or_default();
                if let Some(link) = link {
                    measuring.failed += usize::from(link.error.is_some());
                    self.record_link(link);
                }
                (measuring.done, measuring.total, measuring.link) = (done, total, next);
                if done < total {
                    self.measuring = Some(measuring);
                } else if measuring.again {
                    command = self.measure();
                } else if measuring.asked {
                    let links = format::count(total.div_ceil(2), "link"); // both ways
                    match measuring.failed {
                        0 => self.say(format!("Measured {links}"), true),
                        failed => {
                            let text = format!("{failed} of {total} measures failed");
                            self.say(text, false)
                        }
                    }
                }
            }
            Update::Reply { run, result } => self.reply(run, result),
            Update::Located(result) => {
                if let Some(Popup::Locate(locate)) = &mut self.popup {
                    locate.busy = false;
                    locate.result = Some(result.map(|place| {
                        format!(
                            "No server answers yet at {place}. It connects as soon as one does; \
                             Ctrl-S starts one here."
                        )
                    }));
                }
            }
            Update::Started(result) => {
                let (kind, text) = match &result {
                    Ok(text) => (EventKind::Action, text),
                    Err(text) => (EventKind::Problem, text),
                };
                self.note(kind, "", text.clone());
                if let Some(Popup::Locate(locate)) = &mut self.popup {
                    locate.busy = false;
                    locate.result = Some(result.map(|text| {
                        format!("I {text}. It connects as soon as the server answers.")
                    }));
                }
            }
            Update::Stopped(how) => {
                let first = how.lines().next().unwrap_or_default().to_string();
                self.note(EventKind::Problem, "", first);
                if let Some(Popup::Locate(locate)) = &mut self.popup {
                    locate.busy = false;
                    locate.result = Some(Err(how));
                }
            }
            Update::Problem(text) => {
                if self.events.back().is_none_or(|event| event.text != text) {
                    self.note(EventKind::Problem, "", text.clone());
                }
                self.say(text, false);
            }
        }
        self.rebuild();
        command
    }

    /// Ask where CAPIO is while there is nowhere to connect; stop when a server answers.
    fn ask_or_stop_asking(&mut self) {
        let live = !self.live_nodes().is_empty();
        if live && matches!(self.popup, Some(Popup::Locate(_))) {
            self.popup = None;
            self.say("Connected", true);
        } else if self.snapshot.nowhere && self.ask_where && self.popup.is_none() {
            self.ask_where = false;
            self.open(Popup::Locate(Locate::guess()));
        }
    }

    /// Whether no server ever answered: there is nothing to show in the views.
    pub fn is_waiting(&self) -> bool {
        self.snapshot.servers.is_empty() && self.lost.is_empty()
    }

    fn record_link(&mut self, link: Link) {
        let record = self
            .links
            .entry((link.from.clone(), link.to.clone()))
            .or_default();
        if let Some(ping) = &link.ping {
            record.rtts.push_back(ping.rtt_us_median);
            if record.rtts.len() > MAX_RTTS {
                record.rtts.pop_front();
            }
        }
        let probe = match &link.probe {
            None if link.error.is_none() => record.link.probe.take(), // only the latency was asked
            _ => link.probe.clone(),
        };
        record.link = Link { probe, ..link };
    }

    fn reply(&mut self, run: Run, result: Result<Value, String>) {
        match run.origin.clone() {
            Origin::Console => {
                let ok = result.is_ok();
                let text = match result {
                    Ok(value) => serde_json::to_string_pretty(&value).unwrap_or_default(),
                    Err(error) => error,
                };
                self.console.answer(&Self::asked(&run), text, ok);
            }
            Origin::Config => {
                if let Some(Popup::Config { node, result: slot }) = &mut self.popup
                    && *node == run.node
                {
                    *slot = Some(result);
                }
            }
            Origin::Content => {
                if let Some(Popup::Content(content)) = &mut self.popup
                    && content.node == run.node
                {
                    content.answer(&run.args, result);
                }
            }
            Origin::Action(what) => {
                let (text, ok) = match result {
                    Ok(_) => (what, true),
                    Err(error) => (format!("{what} failed: {error}"), false),
                };
                let kind = if ok {
                    EventKind::Action
                } else {
                    EventKind::Problem
                };
                self.note(kind, &run.node, text.clone());
                // of several actions, the one that failed is the one to read
                if !ok || self.toast.as_ref().is_none_or(|t| t.ok || t.is_over()) {
                    self.say(text, ok);
                }
            }
        }
    }

    pub fn say(&mut self, text: impl Into<String>, ok: bool) {
        self.toast = Some(Toast {
            text: text.into(),
            ok,
            busy: false,
            since: Instant::now(),
        });
    }

    /// Whether something is going on that the user waits for.
    pub fn is_busy(&self) -> bool {
        let reads = matches!(&self.popup, Some(Popup::Content(content)) if content.is_reading());
        reads || self.measuring.is_some() || self.toast.as_ref().is_some_and(|t| t.busy)
    }

    /// The read that the window with the content of a file needs, if any.
    pub fn missing_content(&mut self) -> Option<Command> {
        let Some(Popup::Content(content)) = &mut self.popup else {
            return None;
        };
        let args = content.next()?;
        Some(Command::Run(vec![Run {
            node: content.node.clone(),
            request: Request::Read,
            args,
            origin: Origin::Content,
        }]))
    }

    fn note(&mut self, kind: EventKind, node: &str, text: String) {
        self.event_number += 1;
        self.events.push_back(Event {
            number: self.event_number,
            when: SystemTime::now(),
            kind,
            node: node.to_string(),
            text,
        });
        if self.events.len() > MAX_EVENTS {
            self.events.pop_front();
        }
    }

    /// Record what changed from the snapshot shown to `next`.
    fn note_changes(&mut self, next: &Snapshot) {
        if self.snapshot.taken.is_none() {
            return; // the first one: nothing to compare with
        }
        let old = std::mem::take(&mut self.snapshot);
        for server in &old.servers {
            let gone = next.server(&server.node).is_none();
            if gone {
                self.lost.insert(server.node.clone(), SystemTime::now());
            }
            if gone && server.info.is_some() {
                self.note(EventKind::ServerDown, &server.node, "server is gone".into());
            }
        }
        for error in &next.unreachable {
            if !old.unreachable.contains(error) {
                self.note(EventKind::Problem, "", error.clone());
            }
        }
        for server in &next.servers {
            let node = server.node.as_str();
            self.lost.remove(node);
            let before = old.server(node).filter(|old| old.info.is_some());
            let (Some(before), true) = (before, server.info.is_some()) else {
                if before.is_some() {
                    let error = server.error.clone().unwrap_or_default();
                    let text = if server.control_is_off() {
                        "server runs with its control service off now".to_string()
                    } else {
                        format!("server does not answer: {error}")
                    };
                    self.note(EventKind::ServerDown, node, text);
                } else if server.info.is_some() {
                    self.note(EventKind::ServerUp, node, "server is up".into());
                }
                continue;
            };
            let old_clients: BTreeSet<i64> = before.clients.iter().map(|c| c.tid).collect();
            let new_clients: BTreeSet<i64> = server.clients.iter().map(|c| c.tid).collect();
            for client in &server.clients {
                if !old_clients.contains(&client.tid) {
                    let text = format!("{} ({}) connected", client.app, client.tid);
                    self.note(EventKind::Joined, node, text);
                }
            }
            for client in &before.clients {
                if !new_clients.contains(&client.tid) {
                    let text = format!("{} ({}) left", client.app, client.tid);
                    self.note(EventKind::Left, node, text);
                }
            }
            let old_waiters: BTreeSet<u64> = before.waiters.iter().map(|w| w.id).collect();
            let new_waiters: BTreeSet<u64> = server.waiters.iter().map(|w| w.id).collect();
            let who = |waiter: &Waiter| match &waiter.app {
                Some(app) => format!("{app}: {}", waiter.name),
                None => waiter.name.clone(),
            };
            for waiter in server.waiters.iter().filter(|w| w.kind == "waiter") {
                if !old_waiters.contains(&waiter.id) {
                    self.note(EventKind::Blocked, node, who(waiter));
                }
            }
            for waiter in before.waiters.iter().filter(|w| w.kind == "waiter") {
                if !new_waiters.contains(&waiter.id) {
                    let waited = format::duration(waiter.seconds);
                    let text = format!("{} (after {waited})", who(waiter));
                    self.note(EventKind::Unblocked, node, text);
                }
            }
            let committed: BTreeSet<&str> = before
                .files
                .memory
                .iter()
                .filter(|file| file.committed)
                .map(|file| file.path.as_str())
                .collect();
            for file in server.files.memory.iter().filter(|file| file.committed) {
                if !committed.contains(file.path.as_str()) {
                    self.note(EventKind::Committed, node, file.path.clone());
                }
            }
        }
        self.snapshot = old;
    }

    // ---- what the user does

    /// Handle a key: the command for the poller, if any.
    pub fn key(&mut self, key: KeyEvent) -> Option<Command> {
        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            self.quit = true;
            return None;
        }
        if self.popup.is_some() {
            return self.popup_key(key);
        }
        let command = match self.input {
            Input::Filter => {
                self.filter_key(key);
                None
            }
            Input::Console => self.console_key(key),
            Input::None => self.view_key(key),
        };
        self.rebuild();
        command
    }

    pub fn show(&mut self, tab: Tab) {
        self.tab = tab;
        self.in_matrix = false;
        self.input = if tab == Tab::Console {
            Input::Console // it is there to type in
        } else {
            Input::None
        };
        self.rebuild();
    }

    fn open(&mut self, popup: Popup) {
        self.popup = Some(popup);
        self.popup_scroll = 0;
    }

    /// A key in the window that asks where CAPIO is.
    fn locate_key(&mut self, key: KeyEvent) -> Option<Command> {
        let Some(Popup::Locate(locate)) = &mut self.popup else {
            return None;
        };
        let starts =
            key.code == KeyCode::Char('s') && key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Esc => self.popup = None,
            KeyCode::Up | KeyCode::Down | KeyCode::BackTab => locate.switch(),
            KeyCode::Tab => locate.complete(),
            KeyCode::Enter if locate.busy => {}
            KeyCode::Enter if locate.field == Field::Server && locate.config.is_empty() => {
                locate.switch()
            }
            KeyCode::Char('s') if starts && locate.busy => {}
            KeyCode::Enter | KeyCode::Char('s') if starts || key.code == KeyCode::Enter => {
                match locate.paths() {
                    Ok((server, config)) => {
                        locate.busy = true;
                        locate.result = None;
                        locate.candidates.clear();
                        return Some(if starts {
                            Command::Start { server, config }
                        } else {
                            Command::Locate { server, config }
                        });
                    }
                    Err(wrong) => locate.result = Some(Err(wrong)),
                }
            }
            _ => {
                if locate.line().key(key) {
                    locate.result = None;
                    locate.candidates.clear();
                }
            }
        }
        None
    }

    fn popup_key(&mut self, key: KeyEvent) -> Option<Command> {
        if matches!(self.popup, Some(Popup::Locate(_))) {
            return self.locate_key(key);
        }
        if let Some(Popup::Content(content)) = &mut self.popup {
            match key.code {
                KeyCode::Down | KeyCode::Char('j') => content.step(1),
                KeyCode::Up | KeyCode::Char('k') => content.step(-1),
                KeyCode::PageDown | KeyCode::Char(' ') => content.page(true),
                KeyCode::PageUp => content.page(false),
                KeyCode::Home => content.top = 0,
                KeyCode::End => content.go_to_end(),
                KeyCode::Char('R' | 'r') => content.again(),
                KeyCode::Esc | KeyCode::Char('q' | 'v') => self.popup = None,
                _ => {}
            }
            return None;
        }
        if let Some(Popup::Confirm(pending)) = &self.popup {
            match key.code {
                KeyCode::Char('y' | 'Y') | KeyCode::Enter => {
                    let runs = pending.runs.clone();
                    let going = format!("{}…", pending.going);
                    self.popup = None;
                    self.say(going, true);
                    if let Some(toast) = &mut self.toast {
                        toast.busy = true; // until the server replies
                    }
                    self.with_list(|state, _| state.marked.clear());
                    return Some(Command::Run(runs));
                }
                KeyCode::Char('n' | 'N' | 'q') | KeyCode::Esc => {
                    self.popup = None;
                    self.say("Cancelled: nothing was changed", true);
                }
                _ => {} // a key pressed by mistake neither confirms nor cancels
            }
            return None;
        }
        // the actions on a row work from its details too
        if matches!(self.popup, Some(Popup::Detail)) {
            match key.code {
                KeyCode::Char('m') => return self.measure(),
                KeyCode::Char('r' | 'c' | 'v') => return self.list_key(key),
                _ => {}
            }
        }
        match key.code {
            KeyCode::Down | KeyCode::Char('j') => self.popup_scroll += 1,
            KeyCode::Up | KeyCode::Char('k') => {
                self.popup_scroll = self.popup_scroll.saturating_sub(1)
            }
            KeyCode::PageDown | KeyCode::Char(' ') => self.popup_scroll += PAGE as usize,
            KeyCode::PageUp => self.popup_scroll = self.popup_scroll.saturating_sub(PAGE as usize),
            KeyCode::Home => self.popup_scroll = 0,
            KeyCode::End => self.popup_scroll = usize::MAX / 2, // the drawing stops it at the end
            KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q' | '?' | 'g') => self.popup = None,
            _ => {}
        }
        None
    }

    fn filter_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => {
                self.filter.clear();
                self.input = Input::None;
            }
            KeyCode::Enter | KeyCode::Tab => self.input = Input::None,
            KeyCode::Down => self.with_list(|state, table| state.step(1, &table.rows)),
            KeyCode::Up => self.with_list(|state, table| state.step(-1, &table.rows)),
            _ => {
                self.filter.key(key);
            }
        }
    }

    fn console_key(&mut self, key: KeyEvent) -> Option<Command> {
        match key.code {
            KeyCode::Esc => self.input = Input::None,
            KeyCode::Enter => {
                let line = self.console.submit();
                return self.console_line(&line);
            }
            KeyCode::Tab => {
                let candidates = self.candidates();
                self.console.complete(&candidates);
            }
            KeyCode::Up => self.console.recall(true),
            KeyCode::Down => self.console.recall(false),
            KeyCode::PageUp => self.console.scroll += PAGE as usize,
            KeyCode::PageDown => {
                self.console.scroll = self.console.scroll.saturating_sub(PAGE as usize)
            }
            _ => {
                self.console.line.key(key);
            }
        }
        None
    }

    /// The words that can come next in the console.
    pub fn candidates(&self) -> Vec<String> {
        let nodes = self.live_nodes();
        self.console
            .candidates(&nodes, |node, request| match request {
                Request::Ping | Request::Probe => {
                    nodes.iter().filter(|n| *n != node).cloned().collect()
                }
                Request::Release => self
                    .waiters()
                    .filter(|(on, _)| *on == node)
                    .map(|(_, waiter)| waiter.id.to_string())
                    .collect(),
                Request::Commit | Request::Files => self
                    .snapshot
                    .server(node)
                    .map(|server| server.files.memory.iter().map(|f| f.path.clone()).collect())
                    .unwrap_or_default(),
                _ => Vec::new(),
            })
    }

    /// What the console shows for `run`.
    fn asked(run: &Run) -> String {
        format!("{} {} {}", run.node, run.request.name(), run.args)
            .trim_end()
            .to_string()
    }

    /// A line of the console: `<server> <request> [arguments]`, `help` or `clear`.
    pub fn console_line(&mut self, line: &str) -> Option<Command> {
        let mut words = line.splitn(3, ' ');
        let node = words.next().unwrap_or_default();
        let name = words.next().unwrap_or_default();
        let args = words.next().unwrap_or_default().trim().to_string();
        let fail = |app: &mut App, text: String| {
            app.console.ask(line.to_string());
            app.console.answer(line, text, false);
        };
        match (node, name) {
            ("", _) => {}
            ("clear", _) => self.console.exchanges.clear(),
            ("help" | "?", _) => self.open(Popup::Help),
            (_, "") => fail(self, "a line is <server> <request> [arguments]".into()),
            _ => {
                let Some(request) = Request::parse(name) else {
                    let names: Vec<&str> = Request::ALL.iter().map(|r| r.name()).collect();
                    let names = names.join(" ");
                    fail(self, format!("no request {name}: there are {names}"));
                    return None;
                };
                let run = Run {
                    node: node.to_string(),
                    request,
                    args,
                    origin: Origin::Console,
                };
                if request.changes_state() {
                    let what = Self::asked(&run);
                    self.open(Popup::Confirm(Pending {
                        title: format!("Run {}?", request.name()),
                        items: vec![what.clone()],
                        going: "Sending the request".into(),
                        consequence: "This changes the state of the server.".into(),
                        runs: vec![Run {
                            origin: Origin::Action(what),
                            ..run
                        }],
                    }));
                    return None;
                }
                self.console.ask(Self::asked(&run));
                return Some(Command::Run(vec![run]));
            }
        }
        None
    }

    fn view_key(&mut self, key: KeyEvent) -> Option<Command> {
        let tabs = Tab::ALL.len();
        let next = |app: &App, by: usize| Tab::ALL[(app.tab.index() + by) % tabs];
        match key.code {
            KeyCode::Char('q') => self.quit = true,
            KeyCode::Char('?') => self.open(Popup::Help),
            KeyCode::Char('o') if self.is_waiting() => self.open(Popup::Locate(Locate::guess())),
            KeyCode::Tab => self.show(next(self, 1)),
            KeyCode::BackTab => self.show(next(self, tabs - 1)),
            KeyCode::Char(c @ '1'..='7') => self.show(Tab::ALL[c as usize - '1' as usize]),
            KeyCode::Char(':') => self.show(Tab::Console),
            KeyCode::Char('/') if self.list().is_some() => self.input = Input::Filter,
            KeyCode::Char('R') => {
                self.say("Refreshing", true);
                return Some(Command::Refresh);
            }
            KeyCode::Char('p') => {
                self.paused = !self.paused;
                if !self.paused {
                    return Some(Command::Refresh);
                }
            }
            KeyCode::Char('m') => return self.measure(),
            KeyCode::Char('x') if self.tab == Tab::Overview => {
                self.in_matrix = !self.in_matrix && self.live_nodes().len() > 1;
            }
            KeyCode::Esc if self.in_matrix => self.in_matrix = false,
            KeyCode::Right | KeyCode::Char('l') if self.in_matrix => self.matrix_step(true),
            KeyCode::Left | KeyCode::Char('h') if self.in_matrix => self.matrix_step(false),
            KeyCode::Esc => self.clear_one(),
            KeyCode::Right => self.show(next(self, 1)),
            KeyCode::Left => self.show(next(self, tabs - 1)),
            _ if self.tab == Tab::Links => self.links_key(key),
            _ if self.tab == Tab::Console => match key.code {
                KeyCode::Enter | KeyCode::Char('i') => self.input = Input::Console,
                KeyCode::PageUp => self.console.scroll += PAGE as usize,
                KeyCode::Up => self.console.scroll += 1,
                KeyCode::PageDown => {
                    self.console.scroll = self.console.scroll.saturating_sub(PAGE as usize)
                }
                KeyCode::Down => self.console.scroll = self.console.scroll.saturating_sub(1),
                _ => {}
            },
            _ => return self.list_key(key),
        }
        None
    }

    /// Escape: undo one thing that narrows the view, the last first.
    fn clear_one(&mut self) {
        let marked = self.state().is_some_and(|state| !state.marked.is_empty());
        if marked {
            self.with_list(|state, _| state.marked.clear());
        } else if !self.filter.is_empty() {
            self.filter.clear();
        } else {
            self.scope = None;
        }
    }

    fn links_key(&mut self, key: KeyEvent) {
        let links: Vec<(usize, usize)> = crate::layout::links(self.live_nodes().len()).collect();
        let Some(last) = links.len().checked_sub(1) else {
            return; // no links
        };
        let at = links.iter().position(|link| *link == self.link);
        let at = at.unwrap_or(0);
        self.link = links[match key.code {
            KeyCode::Up | KeyCode::Char('k') => at.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => (at + 1).min(last),
            KeyCode::Home => 0,
            KeyCode::End => last,
            _ => at,
        }];
        if key.code == KeyCode::Enter {
            self.open(Popup::Detail);
        }
    }

    fn list_key(&mut self, key: KeyEvent) -> Option<Command> {
        let move_by = |app: &mut App, by| app.with_list(|state, table| state.step(by, &table.rows));
        match key.code {
            KeyCode::Down | KeyCode::Char('j') => move_by(self, 1),
            KeyCode::Up | KeyCode::Char('k') => move_by(self, -1),
            KeyCode::PageDown => move_by(self, PAGE),
            KeyCode::PageUp => move_by(self, -PAGE),
            KeyCode::Home => self.with_list(|state, table| state.select(0, &table.rows)),
            KeyCode::End => {
                self.with_list(|state, table| state.select(table.rows.len(), &table.rows))
            }
            KeyCode::Char('s') => self.with_list(|state, table| {
                state.sort = (state.sort + 1) % table.columns.len().max(1);
            }),
            KeyCode::Char('S') => self.with_list(|state, _| state.descending = !state.descending),
            KeyCode::Char('f') => self.toggle_scope(),
            KeyCode::Enter if self.selected().is_some() => self.open(Popup::Detail),
            KeyCode::Char('h') if self.tab == Tab::Apps => self.show_history = !self.show_history,
            KeyCode::Char('g') if self.tab == Tab::Overview => return self.ask_config(),
            KeyCode::Char(' ') if matches!(self.tab, Tab::Blocked | Tab::Files) => {
                self.with_list(|state, table| {
                    state.toggle_mark();
                    state.step(1, &table.rows);
                })
            }
            KeyCode::Char('r') if self.tab == Tab::Blocked => self.ask_release(),
            KeyCode::Char('c') if matches!(self.tab, Tab::Blocked | Tab::Files) => {
                self.ask_commit()
            }
            KeyCode::Char('v') if matches!(self.tab, Tab::Blocked | Tab::Files) => {
                self.view_content()
            }
            // never nothing at all: say where the key works
            KeyCode::Char('r') => self.say("r releases a blocked app: go to Blocked (4)", false),
            KeyCode::Char('c') => {
                self.say("c commits a file: go to Files (3) or Blocked (4)", false)
            }
            KeyCode::Char('v') => self.say(
                "v shows what a file holds: go to Files (3) or Blocked (4)",
                false,
            ),
            _ => {}
        }
        None
    }

    fn measure(&mut self) -> Option<Command> {
        if let Some(measuring) = &mut self.measuring {
            // the first one, which starts by itself, has the latency alone
            measuring.again |= !measuring.asked;
            return None;
        }
        let servers = self.live_nodes().len();
        if servers < 2 {
            self.say("A link needs two servers that answer", false);
            return None;
        }
        self.toast = None;
        Some(self.start_measure(5, self.probe_bytes, true))
    }

    /// Measure every link between the servers that answer.
    fn start_measure(&mut self, rounds: u32, bytes: u64, asked: bool) -> Command {
        let nodes = self.live_nodes();
        self.measuring = Some(Measuring {
            total: nodes.len() * (nodes.len() - 1),
            asked,
            ..Default::default()
        });
        Command::Measure {
            nodes,
            rounds,
            bytes,
        }
    }

    /// Show only the server of the selected row, or every server again.
    fn toggle_scope(&mut self) {
        self.scope = match (&self.scope, self.selected()) {
            (None, Some(key)) if self.list() == Some(List::Servers) => Some(key.to_string()),
            (None, Some(key)) if self.list() == Some(List::Events) => self
                .events
                .iter()
                .find(|event| event.number.to_string() == key && !event.node.is_empty())
                .map(|event| event.node.clone()),
            (None, Some(key)) => key.split_once('/').map(|(node, _)| node.to_string()),
            _ => None,
        };
    }

    /// Show what the selected file holds, or the one that the selected app waits for.
    fn view_content(&mut self) {
        let Some(key) = self.state().and_then(|state| state.key.clone()) else {
            return;
        };
        let mut held = if self.tab == Tab::Files {
            views::file(self, &key).into_iter().collect()
        } else {
            let path = self.waiter(&key).and_then(|(_, waiter)| waiter.path());
            path.map_or(Vec::new(), |path| views::holders(self, path))
        };
        // the server that has the most of it, if there are several
        held.sort_by_key(|file| std::cmp::Reverse(file.stored));
        let Some(file) = held.into_iter().next() else {
            self.say(
                "No server holds this file yet: there is nothing to show",
                false,
            );
            return;
        };
        if file.directory {
            self.say("This is a directory: it has no content to show", false);
            return;
        }
        // the home of a file has all of it, the others the parts they used
        let home = file.memory && file.home != file.node && self.live_nodes().contains(&file.home);
        let node = if home { file.home } else { file.node };
        self.toast = None;
        self.open(Popup::Content(Content::new(node, file.path)));
    }

    fn ask_config(&mut self) -> Option<Command> {
        let node = self.selected()?.to_string();
        if !self.live_nodes().contains(&node) {
            self.say(format!("{node} does not answer"), false);
            return None;
        }
        self.open(Popup::Config {
            node: node.clone(),
            result: None,
        });
        Some(Command::Run(vec![Run {
            node,
            request: Request::Config,
            args: String::new(),
            origin: Origin::Config,
        }]))
    }

    /// The rows an action is for: the marked ones, or else the selected one.
    fn targets(&self) -> Vec<String> {
        let Some(state) = self.state() else {
            return Vec::new();
        };
        // the details are of one row, whatever is marked in the list behind
        if state.marked.is_empty() || matches!(self.popup, Some(Popup::Detail)) {
            state.key.clone().into_iter().collect()
        } else {
            state.marked.iter().cloned().collect()
        }
    }

    fn ask_release(&mut self) {
        let targets = self.targets();
        let mut runs = Vec::new();
        let mut items = Vec::new();
        for (node, waiter) in targets.iter().filter_map(|key| self.waiter(key)) {
            if waiter.releasable {
                items.push(format!(
                    "{} on {node}, in {} of {}",
                    views::who(waiter),
                    waiter.request(),
                    waiter.path().unwrap_or("its wait")
                ));
                runs.push(Run {
                    node: node.to_string(),
                    request: Request::Release,
                    args: waiter.id.to_string(),
                    origin: Origin::Action(format!(
                        "Released {} from {} of {}",
                        views::who(waiter),
                        waiter.request(),
                        waiter.path().unwrap_or("its wait")
                    )),
                });
            }
        }
        if runs.is_empty() {
            if !targets.is_empty() {
                self.say(
                    "This wait has no answer to give: commit its file instead (c)",
                    false,
                );
            }
            return;
        }
        let skipped = targets.len() - runs.len();
        let consequence = match (runs.len(), skipped) {
            (1, 0) => views::release_effect(&self.waiter(&targets[0]).unwrap().1.clone()),
            (_, 0) => {
                "The server answers each app now, as if there were nothing to wait for.".into()
            }
            _ => format!("{skipped} of the marked waits cannot be released, and are left alone."),
        };
        self.open(Popup::Confirm(Pending {
            title: format!("Release {}?", format::count(runs.len(), "blocked app")),
            going: format!("Releasing {}", format::count(runs.len(), "blocked app")),
            items,
            consequence,
            runs,
        }));
    }

    fn ask_commit(&mut self) {
        // the server that holds a file commits it: a commit anywhere else wakes nobody
        let mut files: BTreeSet<(String, String)> = BTreeSet::new();
        let mut why_not = "There is no file to commit here";
        for key in self.targets() {
            let holders = if self.tab == Tab::Files {
                views::file(self, &key).into_iter().collect()
            } else if let Some((_, waiter)) = self.waiter(&key)
                && let Some(path) = waiter.path()
            {
                why_not =
                    "No server holds this file, so there is nothing to commit: release the app";
                views::holders(self, path)
            } else {
                Vec::new()
            };
            for file in holders {
                if file.committed {
                    why_not = "The file is committed already";
                } else {
                    files.insert((file.node, file.path));
                }
            }
        }
        if files.is_empty() {
            self.say(why_not, false);
            return;
        }
        let waiting = self
            .waiters()
            .filter(|(_, waiter)| {
                files
                    .iter()
                    .any(|(_, path)| waiter.path() == Some(path.as_str()))
            })
            .count();
        let items = files
            .iter()
            .map(|(node, path)| format!("{path} on {node}"))
            .collect();
        let runs: Vec<Run> = files
            .into_iter()
            .map(|(node, path)| Run {
                node,
                origin: Origin::Action(format!("Committed {path}")),
                request: Request::Commit,
                args: path,
            })
            .collect();
        self.open(Popup::Confirm(Pending {
            title: format!("Commit {}?", format::count(runs.len(), "file")),
            going: format!("Committing {}", format::count(runs.len(), "file")),
            items,
            consequence: format!(
                "Readers take the file as complete, with what it holds now. {} for it.",
                match waiting {
                    0 => "No app waits".to_string(),
                    1 => "1 app waits".to_string(),
                    many => format!("{many} apps wait"),
                }
            ),
            runs,
        }));
    }

    /// Handle the mouse: click to select, wheel to scroll.
    pub fn mouse(&mut self, mouse: MouseEvent) {
        let at = Position::new(mouse.column, mouse.row);
        let wheel = match mouse.kind {
            MouseEventKind::ScrollDown => 3,
            MouseEventKind::ScrollUp => -3,
            _ => 0,
        };
        if wheel != 0 {
            if let Some(Popup::Content(content)) = &mut self.popup {
                content.step(wheel as i64);
            } else if self.popup.is_some() {
                self.popup_scroll = self.popup_scroll.saturating_add_signed(wheel);
            } else if self.tab == Tab::Console {
                self.console.scroll = self.console.scroll.saturating_add_signed(-wheel);
            } else {
                self.with_list(|state, table| state.step(wheel, &table.rows));
            }
            return;
        }
        if mouse.kind != MouseEventKind::Down(MouseButton::Left) || self.popup.is_some() {
            return;
        }
        if let Some((_, tab)) = self.hits.tabs.iter().find(|(area, _)| area.contains(at)) {
            self.show(*tab);
        } else if let Some((_, column)) = self.hits.columns.iter().find(|(a, _)| a.contains(at)) {
            let column = *column;
            self.with_list(|state, _| {
                state.descending = state.sort == column && !state.descending;
                state.sort = column;
            });
            self.rebuild();
        } else if let Some((_, cell)) = self.hits.links.iter().find(|(a, _)| a.contains(at)) {
            self.link = *cell;
        } else if let Some((_, node)) = self.hits.servers.iter().find(|(a, _)| a.contains(at)) {
            let node = node.clone();
            self.select_server(&node);
        } else if let Some((_, cell)) = self.hits.cells.iter().find(|(a, _)| a.contains(at)) {
            let (from, to) = cell.clone();
            self.select_server(&from);
            (self.in_matrix, self.matrix_to) = (true, Some(to));
        } else if let Some((area, first)) = self.hits.rows
            && area.contains(at)
        {
            let row = first + (at.y - area.y) as usize;
            if row < self.table.rows.len() {
                self.with_list(|state, table| state.select(row, &table.rows));
            }
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::model::{ClientEntry, Files, Info, MemoryFile};
    use crate::monitor::ServerSnapshot;

    fn client(tid: i64, app: &str, produced: &[&str]) -> ClientEntry {
        ClientEntry {
            tid,
            pid: tid,
            app: app.into(),
            variant: "memory".into(),
            kind: "pycapio".into(),
            produced: produced.iter().map(|p| p.to_string()).collect(),
        }
    }

    fn waiter(id: u64, tid: i64, app: &str, path: &str) -> Waiter {
        Waiter {
            id,
            kind: "waiter".into(),
            name: format!("read of {path} by {tid}: its commit"),
            seconds: 100.0 - id as f64,
            client: tid,
            app: Some(app.into()),
            releasable: true,
            released: false,
        }
    }

    fn server(
        node: &str,
        clients: Vec<ClientEntry>,
        waiters: Vec<Waiter>,
        path: &str,
    ) -> ServerSnapshot {
        ServerSnapshot {
            node: node.into(),
            info: Some(Info::default()),
            clients,
            waiters,
            files: Files {
                memory: vec![MemoryFile {
                    path: path.into(),
                    home: node.into(),
                    ..Default::default()
                }],
                ..Default::default()
            },
            ..Default::default()
        }
    }

    /// Two servers: "reader" on a and "writer" on b wait for the file that the other writes.
    pub fn world() -> Snapshot {
        Snapshot {
            servers: vec![
                server(
                    "a",
                    vec![client(10, "reader", &["/data/x"]), client(11, "idle", &[])],
                    vec![waiter(1, 10, "reader", "/data/y")],
                    "/data/x",
                ),
                server(
                    "b",
                    vec![client(20, "writer", &["/data/y"])],
                    vec![waiter(2, 20, "writer", "/data/x")],
                    "/data/y",
                ),
            ],
            taken: Some(SystemTime::now()),
            ..Default::default()
        }
    }

    pub fn app_with(snapshot: Snapshot) -> App {
        let mut app = App::new(Vec::new(), Duration::from_secs(2), 1000);
        app.update(Update::Snapshot(Box::new(snapshot)));
        app
    }

    fn press(app: &mut App, keys: &str) -> Option<Command> {
        let mut command = None;
        for c in keys.chars() {
            let code = match c {
                '\n' => KeyCode::Enter,
                '\t' => KeyCode::Tab,
                '\x1b' => KeyCode::Esc,
                '↓' => KeyCode::Down,
                c => KeyCode::Char(c),
            };
            command = app.key(KeyEvent::new(code, KeyModifiers::NONE));
        }
        command
    }

    fn runs(command: Option<Command>) -> Vec<(String, Request, String)> {
        match command {
            Some(Command::Run(runs)) => runs
                .into_iter()
                .map(|run| (run.node, run.request, run.args))
                .collect(),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_release_is_for_the_app_selected_even_when_the_rows_move() {
        let mut app = app_with(world());
        press(&mut app, "4↓");
        assert_eq!(app.selected(), Some("b/2"));
        // an app that waits for longer comes before it
        let mut next = world();
        next.servers[0]
            .waiters
            .push(waiter(0, 11, "idle", "/data/z"));
        app.update(Update::Snapshot(Box::new(next)));
        assert_eq!(app.selected(), Some("b/2"));
        assert!(press(&mut app, "r").is_none()); // it asks first
        assert!(press(&mut app, "x").is_none()); // a stray key does nothing
        let released = runs(press(&mut app, "y"));
        assert_eq!(released, vec![("b".into(), Request::Release, "2".into())]);
    }

    #[test]
    fn marked_apps_are_released_together_and_a_failure_shows() {
        let mut app = app_with(world());
        press(&mut app, "4  r");
        let command = press(&mut app, "y");
        assert_eq!(runs(command.clone()).len(), 2);
        assert!(app.state().unwrap().marked.is_empty());
        let Some(Command::Run(sent)) = command else {
            unreachable!()
        };
        app.update(Update::Reply {
            run: sent[0].clone(),
            result: Err("no waiter".into()),
        });
        app.update(Update::Reply {
            run: sent[1].clone(),
            result: Ok(Value::Null),
        });
        assert!(app.toast.as_ref().unwrap().text.contains("no waiter"));
        assert_eq!(app.events.len(), 2);
    }

    #[test]
    fn a_commit_goes_to_the_server_that_holds_the_file() {
        let mut app = app_with(world());
        press(&mut app, "4"); // reader waits on a, for a file of b
        assert_eq!(app.selected(), Some("a/1"));
        let commit = runs({
            press(&mut app, "c");
            press(&mut app, "y")
        });
        assert_eq!(
            commit,
            vec![("b".into(), Request::Commit, "/data/y".into())]
        );
        // nobody holds it: there is nothing to confirm
        let mut next = world();
        next.servers[1].files.memory.clear();
        app.update(Update::Snapshot(Box::new(next)));
        press(&mut app, "c");
        assert!(app.popup.is_none());
        assert!(app.toast.as_ref().unwrap().text.contains("No server holds"));
    }

    #[test]
    fn a_wait_is_followed_to_its_cause() {
        let mut snapshot = world();
        let app = app_with(snapshot.clone());
        let chain = app.chain("a", 10, "/data/y");
        assert!(chain.deadlock);
        assert_eq!(chain.producers[0].app, "writer");
        // the writer runs: no deadlock
        snapshot.servers[1].waiters.clear();
        let chain = app_with(snapshot).chain("a", 10, "/data/y");
        assert!(!chain.deadlock);
        assert_eq!(chain.producers.len(), 1);
        assert_eq!(chain.producers[0].waits_for, None);
        assert_eq!(app.chain("a", 10, "/nobody"), Chain::default());
    }

    #[test]
    fn control_c_quits_wherever_the_keys_go() {
        for keys in ["", "2/", "7", "?", "4r"] {
            let mut app = app_with(world());
            press(&mut app, keys);
            app.key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
            assert!(app.quit, "{keys}");
        }
    }

    #[test]
    fn escape_undoes_one_thing_at_a_time() {
        let mut app = app_with(world());
        press(&mut app, "2f"); // the server of the selected app
        assert_eq!(app.scope.as_deref(), Some("a"));
        assert_eq!(app.table.rows.len(), 2);
        press(&mut app, "/idle\n");
        assert_eq!((app.table.rows.len(), app.table.total), (1, 2));
        press(&mut app, "\x1b");
        assert_eq!(app.table.rows.len(), 2);
        press(&mut app, "\x1b");
        assert_eq!(app.table.rows.len(), 3);
    }

    #[test]
    fn what_changes_is_an_event_and_a_lost_server_stays_listed() {
        let mut app = app_with(world());
        assert!(app.events.is_empty());
        let mut next = world();
        next.servers[0].clients.remove(1);
        next.servers[0].waiters.clear();
        next.servers[0].files.memory[0].committed = true;
        next.servers.remove(1);
        app.update(Update::Snapshot(Box::new(next)));
        let kinds: Vec<EventKind> = app.events.iter().map(|event| event.kind).collect();
        for kind in [
            EventKind::ServerDown,
            EventKind::Left,
            EventKind::Unblocked,
            EventKind::Committed,
        ] {
            assert!(kinds.contains(&kind), "{kind:?} is not in {kinds:?}");
        }
        assert!(app.lost.contains_key("b"));
        assert_eq!(app.table.rows.len(), 2);
        app.update(Update::Snapshot(Box::new(world())));
        assert!(app.lost.is_empty());
        assert!(app.events.iter().any(|e| e.kind == EventKind::ServerUp));
    }

    #[test]
    fn the_console_completes_sends_and_confirms() {
        let mut app = app_with(world());
        let sent = runs(press(&mut app, "7a pi\tb\n"));
        assert_eq!(sent, vec![("a".into(), Request::Ping, "b".into())]);
        assert!(app.console.exchanges[0].reply.is_none());
        press(&mut app, "a NOPE\n");
        assert!(!app.console.exchanges[1].reply.as_ref().unwrap().1);
        assert!(press(&mut app, "a RELEASE 1\n").is_none());
        assert_eq!(runs(press(&mut app, "y")).len(), 1);
    }

    #[test]
    fn it_asks_where_capio_is_once_and_stops_when_a_server_answers() {
        let nowhere = Snapshot {
            nowhere: true,
            taken: Some(SystemTime::now()),
            ..Default::default()
        };
        let update = |app: &mut App, snapshot: &Snapshot| {
            app.update(Update::Snapshot(Box::new(snapshot.clone())));
        };
        let mut app = app_with(nowhere.clone());
        assert!(app.popup.is_none()); // the command line said where
        app.ask_where = true;
        update(&mut app, &nowhere);
        assert!(matches!(app.popup, Some(Popup::Locate(_))));
        press(&mut app, "q?"); // text here, not keys of the interface
        assert!(!app.quit);
        press(&mut app, "\x1b");
        update(&mut app, &nowhere);
        assert!(app.popup.is_none()); // it does not insist
        press(&mut app, "o");
        assert!(matches!(app.popup, Some(Popup::Locate(_))));
        update(&mut app, &world());
        assert!(app.popup.is_none());
    }

    #[test]
    fn the_window_starts_a_server_and_tells_when_it_stops() {
        let mut app = App::new(Vec::new(), Duration::from_secs(2), 0);
        let start = KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL);
        press(&mut app, "o");
        let result = |app: &App| match &app.popup {
            Some(Popup::Locate(locate)) => locate.result.clone(),
            _ => panic!("no window"),
        };
        if let Some(Popup::Locate(locate)) = &mut app.popup {
            locate.server.set("");
        }
        assert_eq!(app.key(start), None); // no path: it says so
        assert!(matches!(result(&app), Some(Err(_))));
        let config = tempfile::NamedTempFile::new().unwrap();
        if let Some(Popup::Locate(locate)) = &mut app.popup {
            locate.server.set("/bin/sh");
            locate.config.set(config.path().to_str().unwrap());
        }
        assert!(matches!(app.key(start), Some(Command::Start { .. })));
        assert_eq!(app.key(start), None); // once
        app.update(Update::Started(Ok("started it".into())));
        assert!(matches!(result(&app), Some(Ok(text)) if text.contains("started it")));
        app.update(Update::Stopped("it stopped\nbecause".into()));
        assert_eq!(result(&app), Some(Err("it stopped\nbecause".into())));
        assert_eq!(app.events.back().unwrap().text, "it stopped");
    }

    #[test]
    fn the_arrows_go_through_every_view_and_every_link() {
        let mut app = app_with(world());
        let key = |app: &mut App, code| {
            app.key(KeyEvent::new(code, KeyModifiers::NONE));
        };
        for tab in Tab::ALL.iter().cycle().skip(1).take(Tab::ALL.len()) {
            key(&mut app, KeyCode::Right);
            assert_eq!(app.tab, *tab);
            app.input = Input::None; // the console waits for text
        }
        for tab in Tab::ALL.iter().rev() {
            key(&mut app, KeyCode::Left);
            assert_eq!(app.tab, *tab);
            app.input = Input::None;
        }
        let mut third = app.snapshot.servers[0].clone();
        third.node = "c".into();
        app.snapshot.servers.push(third);
        app.show(Tab::Links);
        assert_eq!(app.link, (0, 1));
        for link in [(0, 2), (1, 2), (1, 2)] {
            key(&mut app, KeyCode::Down);
            assert_eq!(app.link, link);
        }
        for link in [(0, 2), (0, 1), (0, 1)] {
            key(&mut app, KeyCode::Up);
            assert_eq!(app.link, link);
        }
        app.snapshot.servers.clear();
        for code in [KeyCode::Down, KeyCode::Up, KeyCode::Char('l')] {
            app.link = (0, 1); // as before the servers left
            key(&mut app, code); // nowhere to go
        }
    }

    #[test]
    fn the_arrows_move_in_the_matrix_after_x() {
        let mut app = app_with(world());
        for name in ["c", "d"] {
            let mut server = app.snapshot.servers[0].clone();
            server.node = name.into();
            app.snapshot.servers.push(server);
        }
        app.rebuild();
        let key = |app: &mut App, code| {
            app.key(KeyEvent::new(code, KeyModifiers::NONE));
            let (from, to) = app.matrix_cell().unwrap();
            format!("{from}{to}")
        };
        press(&mut app, "x");
        assert!(app.in_matrix);
        assert_eq!(app.matrix_cell(), Some(("a".into(), "b".into())));
        let moves = [
            (KeyCode::Right, "ac"),
            (KeyCode::Right, "ad"),
            (KeyCode::Right, "ad"),
            (KeyCode::Down, "bd"),
            (KeyCode::Down, "cd"),
            (KeyCode::Left, "cb"), // not from a server to itself
            (KeyCode::Left, "ca"),
            (KeyCode::Left, "ca"),
            (KeyCode::Up, "ba"),
        ];
        for (code, cell) in moves {
            assert_eq!(
                (key(&mut app, code).as_str(), app.tab),
                (cell, Tab::Overview)
            );
        }
        key(&mut app, KeyCode::Esc);
        assert!(!app.in_matrix);
        app.key(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
        assert_ne!(app.tab, Tab::Overview);
    }

    #[test]
    fn an_action_works_from_the_details_and_says_that_it_is_going_on() {
        let mut app = app_with(world());
        app.show(Tab::Blocked);
        press(&mut app, " "); // a mark on the first row, the second one is selected
        let selected = app.selected().unwrap().to_string();
        let id = app.waiter(&selected).unwrap().1.id.to_string();
        let enter = KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE);
        app.key(enter);
        assert_eq!(app.popup, Some(Popup::Detail));
        press(&mut app, "r");
        let Some(Command::Run(runs)) = app.key(enter) else {
            panic!("Enter confirms");
        };
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].args, id); // the one of the details, not the marked one
        assert!(app.is_busy() && app.toast.as_ref().unwrap().text.contains("Releasing"));
        app.update(Update::Reply {
            run: runs[0].clone(),
            result: Ok(Value::Null),
        });
        let toast = app.toast.as_ref().unwrap();
        assert!(!toast.busy && toast.text.contains("Released"));
    }

    #[test]
    fn a_key_that_does_not_work_here_says_where_it_does() {
        for key in ["r", "c", "v"] {
            let mut app = app_with(world());
            press(&mut app, key);
            assert!(app.toast.as_ref().unwrap().text.contains("(4)"), "{key}");
        }
    }

    #[test]
    fn a_measure_asked_during_the_first_one_follows_it() {
        let mut app = app_with(world());
        assert!(app.measuring.is_some()); // it starts by itself, with the latency alone
        assert_eq!(
            app.key(KeyEvent::new(KeyCode::Char('m'), KeyModifiers::NONE)),
            None
        );
        let command = app.update(Update::Measuring {
            done: 2,
            total: 2,
            link: None,
            next: None,
        });
        assert!(matches!(
            command,
            Some(Command::Measure { bytes: 1000, .. })
        ));
    }

    #[test]
    fn a_pause_keeps_what_is_shown() {
        let mut app = app_with(world());
        press(&mut app, "p");
        app.update(Update::Snapshot(Box::default()));
        assert_eq!(app.snapshot.servers.len(), 2);
        assert_eq!(press(&mut app, "p"), Some(Command::Refresh));
    }

    #[test]
    fn a_latency_alone_keeps_the_bandwidth_of_before() {
        let mut app = app_with(world());
        let measure = |app: &mut App, probe: Option<crate::model::Probe>| {
            app.update(Update::Measuring {
                done: 1,
                total: 2,
                link: Some(Link {
                    from: "a".into(),
                    to: "b".into(),
                    ping: Some(Default::default()),
                    probe,
                    error: None,
                }),
                next: None,
            });
        };
        measure(&mut app, Some(Default::default()));
        measure(&mut app, None);
        let record = &app.links[&("a".to_string(), "b".to_string())];
        assert!(record.link.probe.is_some());
        assert_eq!(record.rtts.len(), 2);
        assert!(app.measuring.is_some());
        assert!(press(&mut app, "m").is_none()); // one measure at a time
    }
}
