//! The state of the interface: what it shows, and what the keys do. Nothing here draws or waits:
//! the keys produce commands for the poller, and the updates of the poller change the state.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::time::SystemTime;

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::model::Waiter;
use crate::monitor::{Link, Snapshot};
use crate::poller::{Command, Update};
use crate::protocol::Request;

/// The views of the interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Topology,
    Servers,
    Apps,
    Files,
    Blocked,
    Links,
    Events,
    Console,
}

impl Tab {
    pub const ALL: [Tab; 8] = [
        Tab::Topology,
        Tab::Servers,
        Tab::Apps,
        Tab::Files,
        Tab::Blocked,
        Tab::Links,
        Tab::Events,
        Tab::Console,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Tab::Topology => "Topology",
            Tab::Servers => "Servers",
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

/// Something that happened between two refreshes.
#[derive(Clone, Debug)]
pub struct Event {
    pub when: SystemTime,
    pub node: String,
    pub text: String,
}

/// An action that changes a server, waiting for the user to confirm it.
#[derive(Clone, Debug, PartialEq)]
pub struct Pending {
    pub node: String,
    pub request: Request,
    pub args: String,
    pub question: String,
}

/// What the keys type into, if anything.
#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    None,
    Filter,
    Console,
    Confirm(Pending),
}

/// The state of the interface.
pub struct App {
    pub tab: Tab,
    pub snapshot: Snapshot,
    pub links: Vec<Link>,
    pub events: VecDeque<Event>,
    /// The selected row of each tab.
    pub selected: BTreeMap<usize, usize>,
    pub filter: String,
    pub input: Input,
    pub console: String,
    /// The replies to the commands, newest last.
    pub replies: Vec<(String, String, bool)>,
    pub status: String,
    /// Whether the Apps view shows the history instead of the clients connected now.
    pub show_history: bool,
    pub probe_bytes: u64,
    pub quit: bool,
}

/// The most events kept.
const MAX_EVENTS: usize = 1000;

impl App {
    pub fn new(probe_bytes: u64) -> App {
        App {
            tab: Tab::Topology,
            snapshot: Snapshot::default(),
            links: Vec::new(),
            events: VecDeque::new(),
            selected: BTreeMap::new(),
            filter: String::new(),
            input: Input::None,
            console: String::new(),
            replies: Vec::new(),
            status: "connecting...".into(),
            show_history: false,
            probe_bytes,
            quit: false,
        }
    }

    /// The selected row of the current tab.
    pub fn row(&self) -> usize {
        self.selected.get(&self.tab.index()).copied().unwrap_or(0)
    }

    fn set_row(&mut self, row: usize) {
        self.selected.insert(self.tab.index(), row);
    }

    /// Whether `text` passes the filter.
    pub fn matches(&self, text: &str) -> bool {
        self.filter.is_empty() || text.to_lowercase().contains(&self.filter.to_lowercase())
    }

    /// The waiters of every server that pass the filter, as the Blocked view lists them.
    pub fn waiters(&self) -> Vec<(String, Waiter)> {
        let mut waiters: Vec<(String, Waiter)> = self
            .snapshot
            .servers
            .iter()
            .flat_map(|server| {
                server
                    .waiters
                    .iter()
                    .filter(|w| w.kind == "waiter")
                    .map(|w| (server.node.clone(), w.clone()))
            })
            .filter(|(node, w)| {
                self.matches(&format!(
                    "{node} {} {}",
                    w.name,
                    w.app.clone().unwrap_or_default()
                ))
            })
            .collect();
        // grouped by app, the longest wait first
        waiters.sort_by(|a, b| {
            a.1.app
                .cmp(&b.1.app)
                .then(b.1.seconds.total_cmp(&a.1.seconds))
        });
        waiters
    }

    /// The files of every server that pass the filter: (node, path, committed).
    pub fn files(&self) -> Vec<(String, String, bool)> {
        let mut files = Vec::new();
        for server in &self.snapshot.servers {
            for file in &server.files.memory {
                files.push((server.node.clone(), file.path.clone(), file.committed));
            }
            for file in &server.files.fs {
                files.push((server.node.clone(), file.path.clone(), file.committed));
            }
        }
        files.retain(|(node, path, _)| self.matches(&format!("{node} {path}")));
        files
    }

    /// The number of rows of the current tab.
    fn rows(&self) -> usize {
        match self.tab {
            Tab::Topology | Tab::Servers => self.snapshot.servers.len(),
            Tab::Apps => self.snapshot.servers.iter().map(|s| s.clients.len()).sum(),
            Tab::Files => self.files().len(),
            Tab::Blocked => self.waiters().len(),
            Tab::Links => self.links.len(),
            Tab::Events => self.events.len(),
            Tab::Console => self.replies.len(),
        }
    }

    /// Apply an update of the poller.
    pub fn update(&mut self, update: Update) {
        match update {
            Update::Snapshot(snapshot) => {
                self.note_changes(&snapshot);
                self.status = format!(
                    "{} servers, {} apps, {} blocked{}",
                    snapshot.servers.len(),
                    snapshot
                        .servers
                        .iter()
                        .map(|s| s.clients.len())
                        .sum::<usize>(),
                    snapshot
                        .servers
                        .iter()
                        .map(|s| s.waiters.iter().filter(|w| w.kind == "waiter").count())
                        .sum::<usize>(),
                    if snapshot.unreachable.is_empty() {
                        String::new()
                    } else {
                        format!(", unreachable: {}", snapshot.unreachable.join(", "))
                    }
                );
                self.snapshot = *snapshot;
            }
            Update::Links(links) => self.links = links,
            Update::Reply { title, text, ok } => {
                self.status = format!("{}: {}", title, if ok { "done" } else { "failed" });
                self.replies.push((title, text, ok));
            }
            Update::Status(status) => self.status = status,
        }
        let rows = self.rows();
        if self.row() >= rows {
            self.set_row(rows.saturating_sub(1));
        }
    }

    /// Record what changed from the snapshot shown to `next`.
    fn note_changes(&mut self, next: &Snapshot) {
        let now = SystemTime::now();
        let mut push = |node: &str, text: String| {
            self.events.push_back(Event {
                when: now,
                node: node.to_string(),
                text,
            });
        };
        let before: BTreeSet<&str> = self
            .snapshot
            .servers
            .iter()
            .map(|s| s.node.as_str())
            .collect();
        let after: BTreeSet<&str> = next.servers.iter().map(|s| s.node.as_str()).collect();
        let first = self.snapshot.taken.is_none();
        for node in after.difference(&before) {
            if !first {
                push(node, "server appeared".into());
            }
        }
        for node in before.difference(&after) {
            push(node, "server is gone".into());
        }
        for server in &next.servers {
            let Some(old) = self.snapshot.server(&server.node) else {
                continue;
            };
            let old_clients: BTreeMap<i64, &str> = old
                .clients
                .iter()
                .map(|c| (c.tid, c.app.as_str()))
                .collect();
            let new_clients: BTreeMap<i64, &str> = server
                .clients
                .iter()
                .map(|c| (c.tid, c.app.as_str()))
                .collect();
            for (tid, app) in &new_clients {
                if !old_clients.contains_key(tid) {
                    push(&server.node, format!("{app} ({tid}) connected"));
                }
            }
            for (tid, app) in &old_clients {
                if !new_clients.contains_key(tid) {
                    push(&server.node, format!("{app} ({tid}) left"));
                }
            }
            let old_waiters: BTreeSet<u64> = old.waiters.iter().map(|w| w.id).collect();
            for waiter in &server.waiters {
                if waiter.kind == "waiter" && !old_waiters.contains(&waiter.id) {
                    push(&server.node, format!("blocked: {}", waiter.name));
                }
            }
            let new_waiters: BTreeSet<u64> = server.waiters.iter().map(|w| w.id).collect();
            for waiter in &old.waiters {
                if waiter.kind == "waiter" && !new_waiters.contains(&waiter.id) {
                    push(&server.node, format!("unblocked: {}", waiter.name));
                }
            }
            let old_committed: BTreeSet<&str> = old
                .files
                .memory
                .iter()
                .filter(|f| f.committed)
                .map(|f| f.path.as_str())
                .collect();
            for file in &server.files.memory {
                if file.committed && !old_committed.contains(file.path.as_str()) {
                    push(&server.node, format!("committed: {}", file.path));
                }
            }
        }
        while self.events.len() > MAX_EVENTS {
            self.events.pop_front();
        }
    }

    /// Handle a key: the command for the poller, if any.
    pub fn key(&mut self, key: KeyEvent) -> Option<Command> {
        match self.input.clone() {
            Input::Confirm(pending) => {
                self.input = Input::None;
                return match key.code {
                    KeyCode::Char('y') | KeyCode::Char('Y') => Some(Command::Run {
                        node: pending.node,
                        request: pending.request,
                        args: pending.args,
                    }),
                    _ => {
                        self.status = "cancelled".into();
                        None
                    }
                };
            }
            Input::Filter => {
                match key.code {
                    KeyCode::Esc => {
                        self.filter.clear();
                        self.input = Input::None;
                    }
                    KeyCode::Enter => self.input = Input::None,
                    KeyCode::Backspace => {
                        self.filter.pop();
                    }
                    KeyCode::Char(c) => self.filter.push(c),
                    _ => {}
                }
                return None;
            }
            Input::Console => {
                match key.code {
                    KeyCode::Esc => self.input = Input::None,
                    KeyCode::Enter => {
                        let line = std::mem::take(&mut self.console);
                        return self.console_command(&line);
                    }
                    KeyCode::Backspace => {
                        self.console.pop();
                    }
                    KeyCode::Char(c) => self.console.push(c),
                    _ => {}
                }
                return None;
            }
            Input::None => {}
        }
        let rows = self.rows();
        match key.code {
            KeyCode::Char('q') => {
                self.quit = true;
                return Some(Command::Quit);
            }
            KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.quit = true;
                return Some(Command::Quit);
            }
            KeyCode::Tab | KeyCode::Right => self.tab = Tab::ALL[(self.tab.index() + 1) % 8],
            KeyCode::BackTab | KeyCode::Left => self.tab = Tab::ALL[(self.tab.index() + 7) % 8],
            KeyCode::Char(c @ '1'..='8') => self.tab = Tab::ALL[c as usize - '1' as usize],
            KeyCode::Down | KeyCode::Char('j') => {
                if self.row() + 1 < rows {
                    self.set_row(self.row() + 1);
                }
            }
            KeyCode::Up | KeyCode::Char('k') => self.set_row(self.row().saturating_sub(1)),
            KeyCode::Home => self.set_row(0),
            KeyCode::End => self.set_row(rows.saturating_sub(1)),
            KeyCode::Char('/') => self.input = Input::Filter,
            KeyCode::Esc => self.filter.clear(),
            KeyCode::Char(':') => {
                self.tab = Tab::Console;
                self.input = Input::Console;
            }
            KeyCode::Char('R') => return Some(Command::Refresh),
            KeyCode::Char('h') if self.tab == Tab::Apps => self.show_history = !self.show_history,
            KeyCode::Char('m') => {
                return Some(Command::Measure {
                    rounds: 5,
                    bytes: self.probe_bytes,
                });
            }
            KeyCode::Char('r') if self.tab == Tab::Blocked => self.ask_release(),
            KeyCode::Char('c') if self.tab == Tab::Blocked || self.tab == Tab::Files => {
                self.ask_commit()
            }
            KeyCode::Char('g') if self.tab == Tab::Servers => {
                if let Some(server) = self.snapshot.servers.get(self.row()) {
                    self.tab = Tab::Console;
                    return Some(Command::Run {
                        node: server.node.clone(),
                        request: Request::Config,
                        args: String::new(),
                    });
                }
            }
            _ => {}
        }
        None
    }

    /// Ask to release the selected waiter.
    fn ask_release(&mut self) {
        let waiters = self.waiters();
        let Some((node, waiter)) = waiters.get(self.row()) else {
            return;
        };
        if !waiter.releasable || waiter.released {
            self.status = format!(
                "waiter {} cannot be released: commit its file instead (c)",
                waiter.id
            );
            return;
        }
        self.input = Input::Confirm(Pending {
            node: node.clone(),
            request: Request::Release,
            args: waiter.id.to_string(),
            question: format!(
                "Release waiter {} on {} ({}: {})? Its app gets an answer now. y/n",
                waiter.id,
                node,
                waiter
                    .app
                    .clone()
                    .unwrap_or_else(|| waiter.client.to_string()),
                waiter.name
            ),
        });
    }

    /// Ask to commit the file of the selected waiter or file.
    fn ask_commit(&mut self) {
        let target = if self.tab == Tab::Blocked {
            self.waiters()
                .get(self.row())
                .and_then(|(node, w)| w.path().map(|p| (node.clone(), p.to_string())))
        } else {
            self.files()
                .get(self.row())
                .map(|(node, path, _)| (node.clone(), path.clone()))
        };
        let Some((node, path)) = target else {
            self.status = "nothing to commit here".into();
            return;
        };
        self.input = Input::Confirm(Pending {
            question: format!(
                "Commit {path} on {node}? The apps waiting for it go on with what it holds. y/n"
            ),
            node,
            request: Request::Commit,
            args: path,
        });
    }

    /// A line of the console: `<node> <REQUEST> [arguments]`, or `help`.
    pub fn console_command(&mut self, line: &str) -> Option<Command> {
        let line = line.trim();
        let mut words = line.splitn(3, ' ');
        let node = words.next().unwrap_or_default();
        let name = words.next().unwrap_or_default();
        let args = words.next().unwrap_or_default().to_string();
        if node.is_empty() || node == "help" || name.is_empty() {
            let names: Vec<&str> = Request::ALL.iter().map(|r| r.name()).collect();
            self.replies.push((
                "help".into(),
                format!(
                    "<node> <request> [arguments]\nrequests: {}\nnodes: {}",
                    names.join(" "),
                    self.snapshot
                        .servers
                        .iter()
                        .map(|s| s.node.as_str())
                        .collect::<Vec<_>>()
                        .join(" ")
                ),
                true,
            ));
            return None;
        }
        let Some(request) = Request::parse(name) else {
            self.status = format!("unknown request {name}: type help");
            return None;
        };
        if request.changes_state() {
            self.input = Input::Confirm(Pending {
                question: format!("Run {} {} on {node}? y/n", request.name(), args),
                node: node.to_string(),
                request,
                args,
            });
            return None;
        }
        Some(Command::Run {
            node: node.to_string(),
            request,
            args,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ClientEntry, MemoryFile};
    use crate::monitor::ServerSnapshot;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn snapshot(apps: &[(i64, &str)], waiter: Option<Waiter>, committed: bool) -> Snapshot {
        Snapshot {
            servers: vec![ServerSnapshot {
                node: "a".into(),
                clients: apps
                    .iter()
                    .map(|(tid, app)| ClientEntry {
                        tid: *tid,
                        pid: *tid,
                        app: app.to_string(),
                        ..Default::default()
                    })
                    .collect(),
                waiters: waiter.into_iter().collect(),
                files: crate::model::Files {
                    memory: vec![MemoryFile {
                        path: "/f".into(),
                        committed,
                        ..Default::default()
                    }],
                    ..Default::default()
                },
                ..Default::default()
            }],
            taken: Some(SystemTime::now()),
            ..Default::default()
        }
    }

    fn waiter(releasable: bool) -> Waiter {
        Waiter {
            id: 4,
            kind: "waiter".into(),
            name: "open of /f by 1: its creation".into(),
            client: 1,
            app: Some("reader".into()),
            releasable,
            ..Default::default()
        }
    }

    #[test]
    fn the_changes_between_two_refreshes_are_events() {
        let mut app = App::new(0);
        app.update(Update::Snapshot(Box::new(snapshot(
            &[(1, "reader")],
            None,
            false,
        ))));
        assert!(app.events.is_empty()); // the first snapshot is no change
        app.update(Update::Snapshot(Box::new(snapshot(
            &[(2, "writer")],
            Some(waiter(true)),
            true,
        ))));
        let texts: Vec<&str> = app.events.iter().map(|e| e.text.as_str()).collect();
        assert!(texts.contains(&"writer (2) connected"));
        assert!(texts.contains(&"reader (1) left"));
        assert!(texts.contains(&"blocked: open of /f by 1: its creation"));
        assert!(texts.contains(&"committed: /f"));
        app.update(Update::Snapshot(Box::default()));
        assert_eq!(app.events.back().unwrap().text, "server is gone");
    }

    #[test]
    fn releasing_a_waiter_asks_first() {
        let mut app = App::new(0);
        app.update(Update::Snapshot(Box::new(snapshot(
            &[],
            Some(waiter(true)),
            false,
        ))));
        app.key(key(KeyCode::Char('5')));
        assert_eq!(app.tab, Tab::Blocked);
        assert!(app.key(key(KeyCode::Char('r'))).is_none());
        assert!(matches!(app.input, Input::Confirm(_)));
        match app.key(key(KeyCode::Char('y'))) {
            Some(Command::Run {
                node,
                request,
                args,
            }) => {
                assert_eq!(node, "a");
                assert_eq!(request, Request::Release);
                assert_eq!(args, "4");
            }
            other => panic!("{other:?}"),
        }
        // and a commit of its file, cancelled
        app.key(key(KeyCode::Char('c')));
        assert!(app.key(key(KeyCode::Char('n'))).is_none());
        assert_eq!(app.input, Input::None);
    }

    #[test]
    fn a_waiter_that_cannot_be_released_says_so() {
        let mut app = App::new(0);
        app.update(Update::Snapshot(Box::new(snapshot(
            &[],
            Some(waiter(false)),
            false,
        ))));
        app.tab = Tab::Blocked;
        app.key(key(KeyCode::Char('r')));
        assert_eq!(app.input, Input::None);
        assert!(app.status.contains("cannot be released"));
    }

    #[test]
    fn the_console_runs_requests_and_confirms_changes() {
        let mut app = App::new(0);
        app.key(key(KeyCode::Char(':')));
        for c in "a info".chars() {
            app.key(key(KeyCode::Char(c)));
        }
        match app.key(key(KeyCode::Enter)) {
            Some(Command::Run { node, request, .. }) => {
                assert_eq!(node, "a");
                assert_eq!(request, Request::Info);
            }
            other => panic!("{other:?}"),
        }
        assert!(app.console_command("a COMMIT /x").is_none());
        assert!(matches!(app.input, Input::Confirm(_)));
        app.input = Input::None;
        assert!(app.console_command("a NOPE").is_none());
        assert!(app.status.contains("unknown request"));
        assert!(app.console_command("help").is_none());
        assert_eq!(app.replies.last().unwrap().0, "help");
    }

    #[test]
    fn the_filter_and_the_tabs_follow_the_keys() {
        let mut app = App::new(0);
        app.update(Update::Snapshot(Box::new(snapshot(
            &[],
            Some(waiter(true)),
            false,
        ))));
        app.tab = Tab::Files;
        assert_eq!(app.files().len(), 1);
        app.key(key(KeyCode::Char('/')));
        app.key(key(KeyCode::Char('z')));
        app.key(key(KeyCode::Enter));
        assert!(app.files().is_empty());
        app.key(key(KeyCode::Esc));
        assert_eq!(app.files().len(), 1);
        app.key(key(KeyCode::Tab));
        assert_eq!(app.tab, Tab::Blocked);
        app.key(key(KeyCode::BackTab));
        assert_eq!(app.tab, Tab::Files);
        assert!(matches!(
            app.key(key(KeyCode::Char('m'))),
            Some(Command::Measure { .. })
        ));
        assert!(matches!(
            app.key(key(KeyCode::Char('q'))),
            Some(Command::Quit)
        ));
        assert!(app.quit);
    }
}
