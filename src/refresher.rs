//! The refresh: which server is asked, for what, and when.
//!
//! One thread finds the servers. A few others, the readers, ask them, each with connections of its
//! own, so a slow server holds up no other. What a server answers is shown as soon as it arrives.
//!
//! The state of a server (its apps, waits and peers) is small. Its list of files can be large, and
//! is read apart and less often. After each reading a server is left alone for REST times as long
//! as it took to answer, so a refresh costs a slow server or link little.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use crate::headscale::HeadscaleNode;
use crate::monitor::{Monitor, Part, Reading, Route, ServerSnapshot, Snapshot, Target};
use crate::poller::Update;
use crate::tailnet::Progress;

/// How many readers there are. A CAPIO server accepts 32 connections at most.
const READERS: usize = 6;
/// How many of them may read lists of files at once, and how many may wait for servers that did
/// not answer before: the others stay free for the state of the servers that answer.
const LISTS_AT_ONCE: usize = 2;
const FAILING_AT_ONCE: usize = 2;
/// How many times as long as its answers took a server is left alone.
const REST: u32 = 30;
/// The longest pauses between two readings of a server, unless the interval is longer.
const STATE_AT_MOST: Duration = Duration::from_secs(8);
const LISTS_AT_MOST: Duration = Duration::from_secs(30);
/// How long the last answer of a server that is silent still counts: until then it is late, not
/// down.
pub const GRACE: Duration = Duration::from_secs(30);
/// When a server that did not answer is asked again: soon at first, then less often.
const RETRY_LATE: Duration = Duration::from_secs(5);
const RETRY_DOWN: Duration = Duration::from_secs(15);
/// The shortest time between two updates of the dashboard.
const PUBLISH_EVERY: Duration = Duration::from_millis(300);
/// How long the first update waits for the servers that did not answer yet.
const FIRST_AFTER: Duration = Duration::from_secs(3);
/// How long a reader keeps a connection that it does not use.
const KEEP_CONNECTION: Duration = Duration::from_secs(60);
/// How many of the last pauses tell how often a server is really read.
const GAPS: usize = 5;

/// The servers that were found, and what else was learned while looking for them.
#[derive(Debug, Default)]
pub struct Found {
    pub routes: Vec<Route>,
    pub headscale: Vec<HeadscaleNode>,
    pub unreachable: Vec<String>,
    pub nowhere: bool,
    pub tailnet: Option<Progress>,
}

/// What the refresh is told.
pub enum Message {
    /// Read this server again now, or the state of all of them if there is none.
    Refresh(Option<String>),
    Found(Found),
    Read(Box<Reading>),
}

/// What a reader is to read.
struct Job {
    node: String,
    target: Target,
    part: Part,
    /// The apps that the history shown was read with.
    known: Option<BTreeSet<i64>>,
}

/// When a part of a server is read.
struct Pace {
    due: Instant,
    busy: bool,
    /// It was asked for while a reading that may be older was going on.
    again: bool,
    /// When all of it was last answered, and what failed since.
    good: Option<Instant>,
    error: Option<String>,
}

impl Pace {
    fn new() -> Pace {
        Pace {
            due: Instant::now(),
            busy: false,
            again: false,
            good: None,
            error: None,
        }
    }

    fn ask_now(&mut self) {
        self.due = Instant::now();
        self.again = self.busy;
    }

    /// A reading ended. Whether its outcome is to be shown: a failure is not while the last good
    /// reading still counts, if `forgive`.
    fn end(&mut self, error: Option<String>, forgive: bool) -> bool {
        self.busy = false;
        if error.is_none() {
            self.good = Some(Instant::now());
        } else if forgive && self.good.is_some_and(|good| good.elapsed() < GRACE) {
            return false;
        }
        self.error = error;
        true
    }

    /// The next reading is after `pause`.
    fn rest(&mut self, pause: Duration) {
        let pause = if self.again { Duration::ZERO } else { pause };
        self.again = false;
        self.due = Instant::now() + pause;
    }
}

/// A server, and what it last answered.
struct Server {
    route: Route,
    /// Nothing until it is read once.
    shown: Option<ServerSnapshot>,
    state: Pace,
    lists: Pace,
    /// The last pauses between two states, and how long the state is left alone.
    gaps: VecDeque<Duration>,
    read: Option<Instant>,
    pause: Duration,
}

impl Server {
    fn new(route: Route) -> Server {
        Server {
            route,
            shown: None,
            state: Pace::new(),
            lists: Pace::new(),
            gaps: VecDeque::new(),
            read: None,
            pause: Duration::ZERO,
        }
    }

    fn is_up(&self) -> bool {
        self.shown.as_ref().is_some_and(|s| s.info.is_some())
    }

    /// How old its state may be before it is late: as long as three of its real pauses.
    fn late_after(&self, interval: Duration) -> Duration {
        let longest = self.gaps.iter().max().copied().unwrap_or(interval);
        let least = Duration::from_secs(10).max(interval * 3);
        (longest * 3).clamp(least, least.max(Duration::from_secs(60)))
    }

    fn apply(&mut self, reading: Reading, interval: Duration) {
        match reading.part {
            Part::State => self.apply_state(reading, interval),
            Part::Lists => self.apply_lists(reading, interval),
        }
        let late_after = self.late_after(interval);
        if let Some(shown) = &mut self.shown {
            let errors = [&self.state.error, &self.lists.error];
            let errors: Vec<&str> = errors.into_iter().flatten().map(String::as_str).collect();
            shown.error = (!errors.is_empty()).then(|| errors.join("; "));
            shown.late_after = late_after;
        }
    }

    fn apply_state(&mut self, reading: Reading, interval: Duration) {
        if !self
            .state
            .end(reading.error.clone(), !reading.control_is_off())
        {
            self.state.rest(RETRY_LATE);
            return;
        }
        if reading.info.is_none() {
            // what it held may not be there any more
            self.shown = Some(ServerSnapshot {
                node: reading.node,
                ..Default::default()
            });
            self.lists = Pace::new();
            (self.read, self.gaps) = (None, VecDeque::new());
            self.state.rest(RETRY_DOWN);
            return;
        }
        let shown = self.shown.get_or_insert_with(|| ServerSnapshot {
            node: reading.node.clone(),
            ..Default::default()
        });
        shown.info = reading.info;
        shown.taken = Some(reading.at);
        shown.missing.extend(reading.missing);
        // a list that is missing failed: the one before it is shown, with the error
        if let Some(peers) = reading.peers {
            shown.peers = Some(peers);
        }
        if let Some(clients) = reading.clients {
            shown.clients = clients;
        }
        if let Some(waiters) = reading.waiters {
            shown.waiters = waiters;
        }
        if let Some(history) = reading.history {
            shown.history = history;
        }
        if let Some(read) = self.read.replace(Instant::now()) {
            self.gaps.push_back(read.elapsed());
            if self.gaps.len() > GAPS {
                self.gaps.pop_front();
            }
        }
        self.pause = pause(reading.took, interval, STATE_AT_MOST);
        self.state.rest(self.pause);
    }

    fn apply_lists(&mut self, reading: Reading, interval: Duration) {
        let Some(shown) = self.shown.as_mut().filter(|shown| shown.info.is_some()) else {
            self.lists = Pace::new(); // it went down in the meantime
            return;
        };
        if !self.lists.end(reading.error.clone(), true) {
            self.lists.rest(RETRY_DOWN);
            return;
        }
        shown.missing.extend(reading.missing);
        if let Some(files) = reading.files {
            shown.files = files;
            shown.lists_taken = Some(reading.at);
        }
        if let Some(history) = reading.history {
            shown.history = history;
        }
        let pause = pause(reading.took, interval, LISTS_AT_MOST);
        self.lists.rest(pause.max(self.pause));
    }
}

/// How long a server that took `took` to answer is left alone.
pub fn pause(took: Duration, interval: Duration, at_most: Duration) -> Duration {
    (took * REST).clamp(interval, at_most.max(interval))
}

/// The refresh of all the servers.
pub struct Refresher {
    interval: Duration,
    servers: BTreeMap<String, Server>,
    found: Option<Found>,
    found_at: SystemTime,
    jobs: Sender<Job>,
    /// Something changed since the last update.
    changed: bool,
    published: Option<Instant>,
    /// How many servers the last update had.
    published_servers: usize,
    /// Since when there are servers to show, if the last update had none.
    waiting: Option<Instant>,
}

impl Refresher {
    /// Read the servers that `messages` tells of every `interval` or less often, and send what they
    /// answer to `updates`. The readers answer through `sender`, the other end of `messages`.
    pub fn run(
        interval: Duration,
        timeout: Duration,
        messages: &Receiver<Message>,
        sender: &Sender<Message>,
        updates: &Sender<Update>,
    ) {
        let (jobs, taken) = mpsc::channel();
        let taken = Arc::new(Mutex::new(taken));
        for _ in 0..READERS {
            let (taken, sender) = (taken.clone(), sender.clone());
            thread::spawn(move || reader(&taken, timeout, &sender));
        }
        let mut this = Refresher {
            interval,
            servers: BTreeMap::new(),
            found: None,
            found_at: SystemTime::now(),
            jobs,
            changed: false,
            published: None,
            published_servers: 0,
            waiting: None,
        };
        loop {
            this.dispatch();
            if this.publish_at().is_some_and(|at| at <= Instant::now()) {
                let update = Update::Snapshot(Box::new(this.snapshot()));
                if updates.send(update).is_err() {
                    return;
                }
            }
            match messages.recv_timeout(this.sleep()) {
                Ok(message) => this.take(message),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn take(&mut self, message: Message) {
        match message {
            Message::Refresh(Some(node)) => {
                if let Some(server) = self.servers.get_mut(&node) {
                    server.state.ask_now();
                    server.lists.ask_now();
                }
            }
            Message::Refresh(None) => {
                for server in self.servers.values_mut() {
                    server.state.ask_now();
                }
            }
            Message::Found(found) => {
                let there = |node: &String| found.routes.iter().any(|route| route.node == *node);
                self.servers.retain(|node, _| there(node));
                for route in &found.routes {
                    self.servers
                        .entry(route.node.clone())
                        .or_insert_with(|| Server::new(route.clone()))
                        .route = route.clone();
                }
                self.found = Some(found);
                self.found_at = SystemTime::now();
                self.changed = true;
            }
            Message::Read(reading) => {
                if let Some(server) = self.servers.get_mut(&reading.node) {
                    server.apply(*reading, self.interval);
                    self.changed = true;
                }
            }
        }
        if self.published_servers == 0 && !self.servers.is_empty() {
            self.waiting.get_or_insert_with(Instant::now);
        } else {
            self.waiting = None;
        }
    }

    /// Give the readers what is due, the longest due first.
    fn dispatch(&mut self) {
        let now = Instant::now();
        let mut due = Vec::new();
        let (mut busy, mut lists, mut failing) = (0, 0, 0);
        for (node, server) in &self.servers {
            let fails = server.shown.is_some() && server.state.error.is_some();
            busy += usize::from(server.state.busy) + usize::from(server.lists.busy);
            lists += usize::from(server.lists.busy);
            failing += usize::from(fails && server.state.busy);
            if !server.state.busy && server.state.due <= now {
                due.push((server.state.due, Part::State, fails, node.clone()));
            }
            if server.is_up() && !server.lists.busy && server.lists.due <= now {
                due.push((server.lists.due, Part::Lists, false, node.clone()));
            }
        }
        due.sort_by_key(|(due, ..)| *due);
        for (_, part, fails, node) in due {
            let held = busy >= READERS
                || (part == Part::Lists && lists >= LISTS_AT_ONCE)
                || (fails && failing >= FAILING_AT_ONCE);
            let Some(server) = self.servers.get_mut(&node).filter(|_| !held) else {
                continue;
            };
            let known = server.shown.as_ref().filter(|s| s.info.is_some());
            let job = Job {
                known: known.map(ServerSnapshot::tids),
                target: server.route.target.clone(),
                node,
                part,
            };
            if self.jobs.send(job).is_ok() {
                busy += 1;
                lists += usize::from(part == Part::Lists);
                failing += usize::from(fails);
                match part {
                    Part::State => server.state.busy = true,
                    Part::Lists => server.lists.busy = true,
                }
            }
        }
    }

    /// When the dashboard is to be told what changed, if something did. The first update waits a
    /// little for every server.
    fn publish_at(&self) -> Option<Instant> {
        if !self.changed {
            return None;
        }
        let first = self.waiting.map(|since| {
            let unread = self.servers.values().any(|server| server.shown.is_none());
            if unread { since + FIRST_AFTER } else { since }
        });
        let next = self.published.map(|at| at + PUBLISH_EVERY);
        Some(first.max(next).unwrap_or_else(Instant::now))
    }

    /// How long nothing is to be done, unless a message comes.
    fn sleep(&self) -> Duration {
        let now = Instant::now();
        let paces = self.servers.values().flat_map(|server| {
            let lists = server.is_up().then_some(&server.lists);
            [Some(&server.state), lists].into_iter().flatten()
        });
        // what is due already waits for a reader, which sends a message when it is free
        let due = paces.filter(|pace| !pace.busy).map(|pace| pace.due);
        let due = due.filter(|due| *due > now);
        let next = due.chain(self.publish_at()).min();
        let longest = Duration::from_secs(60);
        next.map_or(longest, |next| next.saturating_duration_since(now))
            .min(longest)
    }

    /// What every server last answered.
    fn snapshot(&mut self) -> Snapshot {
        let mut snapshot = Snapshot::default();
        for server in self.servers.values() {
            if let Some(shown) = &server.shown {
                snapshot.servers.push(ServerSnapshot {
                    via: server.route.target.endpoint.to_string(),
                    direct: server.route.direct,
                    ..shown.clone()
                });
            }
        }
        let read = snapshot.servers.iter().filter_map(|server| server.taken);
        snapshot.taken = Some(read.max().unwrap_or(self.found_at));
        if let Some(found) = &self.found {
            snapshot.headscale = found.headscale.clone();
            snapshot.unreachable = found.unreachable.clone();
            snapshot.nowhere = found.nowhere;
            snapshot.tailnet = found.tailnet.clone();
        }
        self.changed = false;
        self.published = Some(Instant::now());
        self.published_servers = snapshot.servers.len();
        if self.published_servers > 0 {
            self.waiting = None;
        }
        snapshot
    }
}

/// Run jobs until there are no more. The connections to each endpoint are kept for the next ones.
fn reader(jobs: &Mutex<Receiver<Job>>, timeout: Duration, results: &Sender<Message>) {
    let mut monitors: BTreeMap<String, (Instant, Monitor)> = BTreeMap::new();
    loop {
        let job = jobs.lock().unwrap_or_else(PoisonError::into_inner).recv();
        let Ok(job) = job else { return };
        monitors.retain(|_, (used, _)| used.elapsed() < KEEP_CONNECTION);
        let (used, monitor) = monitors
            .entry(job.target.endpoint.to_string())
            .or_insert_with(|| {
                let monitor = Monitor::new(vec![job.target.clone()], timeout);
                (Instant::now(), monitor)
            });
        let reading = monitor.read(&job.node, job.part, job.known.as_ref());
        *used = Instant::now();
        if results.send(Message::Read(Box::new(reading))).is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Info;
    use crate::protocol::Endpoint;

    const SECOND: Duration = Duration::from_secs(1);

    fn server() -> Server {
        let endpoint = Endpoint::Mtcl("a:1".into());
        Server::new(Route {
            node: "a".into(),
            target: Target {
                endpoint,
                token: None,
                found: false,
            },
            direct: true,
        })
    }

    fn reading(part: Part, error: Option<&str>) -> Reading {
        Reading {
            info: error.is_none().then(Info::default),
            error: error.map(str::to_string),
            took: Duration::from_millis(200),
            ..Reading::new("a", part)
        }
    }

    fn long_ago(pace: &mut Pace) {
        pace.good = Instant::now().checked_sub(GRACE);
    }

    #[test]
    fn a_silent_server_is_late_before_it_is_down() {
        let mut server = server();
        server.apply(reading(Part::State, None), SECOND);
        assert!(server.is_up());
        server.apply(reading(Part::State, Some("no answer")), SECOND);
        assert!(server.is_up());
        assert!(server.shown.as_ref().unwrap().error.is_none());
        long_ago(&mut server.state);
        server.apply(reading(Part::State, Some("no answer")), SECOND);
        assert!(!server.is_up());
        let error = server.shown.as_ref().unwrap().error.as_deref();
        assert_eq!(error, Some("no answer"));
    }

    #[test]
    fn a_server_that_turns_its_control_off_says_so_at_once() {
        let mut server = server();
        server.apply(reading(Part::State, None), SECOND);
        let off = "the control service is not enabled on this server";
        server.apply(reading(Part::State, Some(off)), SECOND);
        assert!(server.shown.unwrap().control_is_off());
    }

    #[test]
    fn a_list_that_fails_leaves_the_one_before() {
        let mut server = server();
        server.apply(reading(Part::State, None), SECOND);
        let mut lists = reading(Part::Lists, None);
        lists.files = Some(crate::causes::tests::server("a", vec![], vec![], "/x").files);
        server.apply(lists, SECOND);
        long_ago(&mut server.lists);
        server.apply(reading(Part::Lists, Some("FILES: no answer")), SECOND);
        let shown = server.shown.unwrap();
        assert_eq!(shown.files.memory.len(), 1);
        assert_eq!(shown.error.as_deref(), Some("FILES: no answer"));
    }

    #[test]
    fn a_slow_server_is_asked_less_often_and_is_late_later() {
        let millis = Duration::from_millis;
        assert_eq!(pause(millis(1), SECOND * 2, STATE_AT_MOST), SECOND * 2);
        assert_eq!(pause(millis(200), SECOND * 2, STATE_AT_MOST), SECOND * 6);
        assert_eq!(pause(SECOND * 5, SECOND * 2, STATE_AT_MOST), STATE_AT_MOST);
        assert_eq!(pause(SECOND, SECOND * 60, STATE_AT_MOST), SECOND * 60);
        let mut server = server();
        assert_eq!(server.late_after(SECOND * 2), SECOND * 10);
        server.gaps.push_back(SECOND * 8);
        assert_eq!(server.late_after(SECOND * 2), SECOND * 24);
        server.gaps.push_back(SECOND * 300);
        assert_eq!(server.late_after(SECOND * 2), SECOND * 60);
    }

    #[test]
    fn what_is_asked_during_a_reading_is_read_after_it() {
        let mut server = server();
        server.state.busy = true;
        server.state.ask_now();
        server.apply(reading(Part::State, None), SECOND * 60);
        assert!(server.state.due <= Instant::now());
        server.apply(reading(Part::State, None), SECOND * 60);
        assert!(server.state.due > Instant::now() + SECOND * 50);
    }
}
