//! What the dashboard knows: the last snapshot, and what the ones before it tell, such as the
//! servers that are gone, the events, the measures of the links and how fast things grow. The
//! updates of the poller change it. `view.rs` writes it for the page.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::causes::waiting;
use crate::format;
use crate::model::Waiter;
use crate::monitor::{Link, MONITOR, ServerSnapshot, Snapshot};
use crate::poller::{Command, Measure, Update};

/// How many events are kept.
const MAX_EVENTS: usize = 1000;
/// How many points the time histories have.
const MAX_POINTS: usize = 450;
/// The shortest time between two points: the servers answer one by one, and each changes the last.
const POINT_EVERY_MS: i64 = 2000;
/// How many measures of a link are kept.
const MAX_MEASURES: usize = 120;
/// How long a server that is gone stays listed.
const FORGET_AFTER_MS: i64 = 3_600_000;
/// The round trips of a measure that the user asks for, and of one that starts by itself.
const ROUNDS: u32 = 5;
const LIGHT_ROUNDS: u32 = 3;
/// How often the latency from the monitor is measured by itself: a few HELLO, so it can be more often
/// than the links between the servers, but not at each refresh.
const MONITOR_EVERY: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    ServerUp,
    ServerDown,
    Connected,
    Left,
    Blocked,
    Unblocked,
    Committed,
    /// Something that the user did here.
    Action,
    Problem,
}

/// Something that happened between two refreshes.
#[derive(Clone, Debug, Serialize)]
pub struct Event {
    pub number: u64,
    pub ms: i64,
    pub kind: EventKind,
    pub node: String,
    pub text: String,
}

/// The totals at one refresh.
#[derive(Clone, Copy, Debug, Default)]
pub struct Point {
    pub ms: i64,
    pub servers: usize,
    pub apps: usize,
    pub blocked: usize,
    pub stored: i64,
}

/// The last measure of a link, and the ones before it.
#[derive(Clone, Debug, Default, Serialize)]
pub struct LinkRecord {
    #[serde(flatten)]
    pub link: Link,
    pub measured_ms: i64,
    /// When each round trip was measured, and its median in µs.
    pub trips: VecDeque<(i64, f64)>,
    /// When each bandwidth was measured, in Mbit/s.
    pub rates: VecDeque<(i64, f64)>,
}

/// The measure of the links that the user asked for, while it goes on.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Measuring {
    pub done: usize,
    pub total: usize,
    /// The link that is being measured.
    pub link: Option<(String, String)>,
    pub failed: usize,
}

/// A number that grows, as it was at the last refresh, and how fast it grew before.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Growth {
    value: i64,
    ms: i64,
    /// How much it grew in a second, between the last two refreshes.
    pub per_second: f64,
    /// When it last changed.
    pub changed_ms: i64,
}

impl Growth {
    fn first(value: i64, ms: i64) -> Growth {
        Growth {
            value,
            ms,
            per_second: 0.0,
            changed_ms: ms,
        }
    }

    fn next(self, value: i64, ms: i64) -> Growth {
        if ms <= self.ms {
            return self; // it was not read again
        }
        let seconds = (ms - self.ms) as f64 / 1000.0;
        let grown = value - self.value;
        Growth {
            value,
            ms,
            per_second: grown.max(0) as f64 / seconds,
            changed_ms: if grown == 0 { self.changed_ms } else { ms },
        }
    }
}

/// Follow the numbers in `now`, each with when it was read; those that are not there any more are
/// forgotten.
fn follow<K: Ord>(old: &BTreeMap<K, Growth>, now: Vec<(K, i64, i64)>) -> BTreeMap<K, Growth> {
    now.into_iter()
        .map(|(key, value, ms)| {
            let growth = match old.get(&key) {
                Some(growth) => growth.next(value, ms),
                None => Growth::first(value, ms),
            };
            (key, growth)
        })
        .collect()
}

/// A file of a server: its node, whether it is in memory, and its path.
pub type FileKey = (String, bool, String);

/// When a connection was read, and the bytes it received and sent in a second.
pub type Speed = (i64, i64, i64);

#[derive(Default)]
pub struct State {
    pub snapshot: Snapshot,
    /// The servers that are gone, and since when.
    pub lost: BTreeMap<String, i64>,
    /// When each server last answered.
    pub answered: BTreeMap<String, i64>,
    /// The name of the machine of each server in the tailnet, if it told it.
    pub hosts: BTreeMap<String, String>,
    pub links: BTreeMap<(String, String), LinkRecord>,
    pub events: VecDeque<Event>,
    pub points: VecDeque<Point>,
    pub measuring: Option<Measuring>,
    /// The size of each file that is being written.
    pub files: BTreeMap<FileKey, Growth>,
    /// The bytes that each server received from, and sent to, each peer in the tailnet.
    pub received: BTreeMap<(String, String), Growth>,
    pub sent: BTreeMap<(String, String), Growth>,
    /// The speeds of each of these connections.
    pub traffic: BTreeMap<(String, String), VecDeque<Speed>>,
    /// The pairs of servers that do not list each other, and since when.
    pub apart: BTreeMap<(String, String), i64>,
    /// How often the round trips are measured without being asked, if ever.
    pub ping_every: Option<Duration>,
    /// The bytes of a probe of the bandwidth.
    pub probe_bytes: u64,
    last_event: u64,
    /// Whether a measure is going on, whoever asked for it.
    busy: bool,
    pinged: Option<Instant>,
    /// When the latency from the monitor was last measured by itself.
    monitor_pinged: Option<Instant>,
}

impl State {
    pub fn new(ping_every: Option<Duration>, probe_bytes: u64) -> State {
        State {
            ping_every,
            probe_bytes,
            ..Default::default()
        }
    }

    /// The servers that answer.
    pub fn live_nodes(&self) -> Vec<String> {
        let live = self.snapshot.servers.iter().filter(|s| s.info.is_some());
        live.map(|server| server.node.clone()).collect()
    }

    /// The links from this monitor to the servers that answer it directly: their latency is its
    /// own, while a relayed one would add that of the relay.
    fn monitor_links(&self) -> Vec<(String, String)> {
        let direct = self.snapshot.servers.iter();
        let direct = direct.filter(|s| s.info.is_some() && s.direct);
        direct
            .map(|server| (MONITOR.to_string(), server.node.clone()))
            .collect()
    }

    /// The apps that wait, on every server.
    pub fn waiters(&self) -> impl Iterator<Item = (&str, &Waiter)> {
        let servers = self.snapshot.servers.iter();
        servers.flat_map(|server| waiting(server).map(|waiter| (server.node.as_str(), waiter)))
    }

    /// The server that runs on the machine `host` of the tailnet, or else the name of the machine.
    pub fn server_on<'a>(&'a self, host: &'a str) -> &'a str {
        // a server that answers goes before one that is gone from the same machine
        let on = |live: bool| {
            let mut hosts = self.hosts.iter();
            let found = hosts.find(|(node, name)| {
                name.eq_ignore_ascii_case(host) && self.lost.contains_key(*node) != live
            });
            found.map(|(node, _)| node.as_str())
        };
        on(true).or_else(|| on(false)).unwrap_or(host)
    }

    pub fn note(&mut self, kind: EventKind, node: &str, text: impl Into<String>) {
        self.last_event += 1;
        self.events.push_back(Event {
            number: self.last_event,
            ms: format::now_ms(),
            kind,
            node: node.to_string(),
            text: text.into(),
        });
        if self.events.len() > MAX_EVENTS {
            self.events.pop_front();
        }
    }

    /// Apply an update of the poller: the command that it leads to, if any.
    pub fn update(&mut self, update: Update) -> Option<Command> {
        match update {
            Update::Snapshot(snapshot) => {
                self.note_changes(&snapshot);
                self.snapshot = *snapshot;
                self.follow();
                return self.measure_alone();
            }
            Update::Measuring {
                done,
                total,
                link,
                next,
                asked,
            } => {
                let failed = link.as_ref().is_some_and(|link| link.error.is_some());
                if let Some(link) = link {
                    self.record_link(*link);
                }
                self.busy = done < total;
                if asked && let Some(mut measuring) = self.measuring.take() {
                    measuring.failed += usize::from(failed);
                    (measuring.done, measuring.total, measuring.link) = (done, total, next);
                    if done < total {
                        self.measuring = Some(measuring);
                    } else if measuring.failed > 0 {
                        let text = format!("{} of {total} measures failed", measuring.failed);
                        self.note(EventKind::Problem, "", text);
                    } else {
                        let text = format!("Measured {}", format::count(total, "link"));
                        self.note(EventKind::Action, "", text);
                    }
                }
            }
            Update::Problem(text) => {
                if self.events.back().is_none_or(|event| event.text != text) {
                    self.note(EventKind::Problem, "", text);
                }
            }
        }
        None
    }

    /// Measure `links`, or every link in both directions if there are none, as the user asked.
    pub fn measure(&mut self, links: Vec<(String, String)>) -> Result<Command, String> {
        if self.measuring.is_some() {
            return Err("A measure is going on already.".into());
        }
        let live = self.live_nodes();
        let links = if links.is_empty() {
            let all = live.iter().flat_map(|from| {
                let others = live.iter().filter(move |to| *to != from);
                others.map(move |to| (from.clone(), to.clone()))
            });
            // the latency from the monitor first: it is quick, and has no bandwidth to probe
            self.monitor_links().into_iter().chain(all).collect()
        } else {
            links
        };
        if links.is_empty() {
            return Err("A link needs two servers that answer.".into());
        }
        if let Some((from, to)) = links.iter().find(|(from, to)| {
            from == to || !(live.contains(from) || from == MONITOR) || !live.contains(to)
        }) {
            return Err(format!("There is no link from {from} to {to} to measure."));
        }
        self.measuring = Some(Measuring {
            total: links.len(),
            ..Default::default()
        });
        self.busy = true;
        Ok(Command::Measure(Measure {
            links,
            rounds: ROUNDS,
            bytes: self.probe_bytes,
            asked: true,
        }))
    }

    /// The round trips to measure without being asked: those of the links that have none yet, and
    /// all of them from time to time. One direction is enough for them.
    fn measure_alone(&mut self) -> Option<Command> {
        let every = self.ping_every?;
        if self.busy {
            return None;
        }
        let live = self.live_nodes();
        let mut links: Vec<(String, String)> = Vec::new();
        for (index, from) in live.iter().enumerate() {
            links.extend(
                live[index + 1..]
                    .iter()
                    .map(|to| (from.clone(), to.clone())),
            );
        }
        let mut monitor = self.monitor_links();
        {
            // a link that was never measured goes now, the others when their time comes
            let known =
                |from: &String, to: &String| self.links.contains_key(&(from.clone(), to.clone()));
            if self.pinged.is_some_and(|pinged| pinged.elapsed() < every) {
                links.retain(|(from, to)| !known(from, to) && !known(to, from));
            }
            if self
                .monitor_pinged
                .is_some_and(|pinged| pinged.elapsed() < MONITOR_EVERY)
            {
                monitor.retain(|(from, to)| !known(from, to));
            }
        }
        let now = Some(Instant::now());
        if !links.is_empty() {
            self.pinged = now;
        }
        if !monitor.is_empty() {
            self.monitor_pinged = now;
        }
        // the monitor first: it is quick
        let links: Vec<_> = monitor.into_iter().chain(links).collect();
        if links.is_empty() {
            return None;
        }
        self.busy = true;
        Some(Command::Measure(Measure {
            links,
            rounds: LIGHT_ROUNDS,
            bytes: 0,
            asked: false,
        }))
    }

    fn record_link(&mut self, link: Link) {
        let now = format::now_ms();
        let key = (link.from.clone(), link.to.clone());
        let record = self.links.entry(key).or_default();
        let keep = |history: &mut VecDeque<(i64, f64)>, value: f64| {
            history.push_back((now, value));
            if history.len() > MAX_MEASURES {
                history.pop_front();
            }
        };
        if let Some(ping) = &link.ping {
            keep(&mut record.trips, ping.rtt_us_median);
        }
        if let Some(probe) = &link.probe {
            keep(&mut record.rates, probe.mbit_s);
        }
        let probe = match &link.probe {
            None if link.error.is_none() => record.link.probe.take(), // only the latency was asked
            _ => link.probe.clone(),
        };
        record.link = Link { probe, ..link };
        record.measured_ms = now;
    }

    /// What the new snapshot adds to the histories.
    fn follow(&mut self) {
        let now = self
            .snapshot
            .taken
            .map_or_else(format::now_ms, format::milliseconds);
        let mut files = Vec::new();
        let (mut received, mut sent) = (Vec::new(), Vec::new());
        let mut sees: BTreeMap<&str, &Vec<String>> = BTreeMap::new();
        let mut point = Point {
            ms: now,
            blocked: self.waiters().count(),
            ..Default::default()
        };
        for server in self.snapshot.servers.iter().filter(|s| s.info.is_some()) {
            let node = &server.node;
            let read = server.taken.map_or(now, format::milliseconds);
            let listed = server.lists_taken.map_or(now, format::milliseconds);
            self.answered.insert(node.clone(), read);
            point.servers += 1;
            point.apps += server.clients.len();
            for file in &server.files.memory {
                point.stored += file.stored;
                if !file.committed && !file.directory {
                    files.push(((node.clone(), true, file.path.clone()), file.size, listed));
                }
            }
            for file in &server.files.fs {
                if !file.committed && !file.directory {
                    files.push(((node.clone(), false, file.path.clone()), file.size, listed));
                }
            }
            if let Some(peers) = &server.peers {
                sees.insert(node, &peers.nodes);
                if let Some(host) = peers.host() {
                    self.hosts.insert(node.clone(), host.to_string());
                }
                for link in peers.tailnet_links() {
                    let key = (node.clone(), link.peer);
                    received.push((key.clone(), link.rx_bytes as i64, read));
                    sent.push((key, link.tx_bytes as i64, read));
                }
            }
        }
        let mut apart = BTreeMap::new();
        for (a, seen_by_a) in &sees {
            for (b, seen_by_b) in
                sees.range::<str, _>((std::ops::Bound::Excluded(*a), std::ops::Bound::Unbounded))
            {
                let lists = |list: &Vec<String>, node: &str| list.iter().any(|n| n == node);
                if !lists(seen_by_a, b) || !lists(seen_by_b, a) {
                    let pair = (a.to_string(), b.to_string());
                    let since = self.apart.get(&pair).copied().unwrap_or(now);
                    apart.insert(pair, since);
                }
            }
        }
        self.files = follow(&self.files, files);
        let received = follow(&self.received, received);
        self.sent = follow(&self.sent, sent);
        for (key, growth) in &received {
            // the first reading has no speed, and one that is seen again adds nothing
            if self.received.get(key).is_none_or(|old| old.ms == growth.ms) {
                continue;
            }
            let sent = self.sent.get(key).map_or(0.0, |sent| sent.per_second);
            let point = (
                growth.ms,
                growth.per_second.round() as i64,
                sent.round() as i64,
            );
            // most machines of a tailnet never talk: their connection starts with its first byte
            if !self.traffic.contains_key(key) && (point.1, point.2) == (0, 0) {
                continue;
            }
            let points = self.traffic.entry(key.clone()).or_default();
            points.push_back(point);
            if points.len() > MAX_POINTS {
                points.pop_front();
            }
        }
        self.received = received;
        self.apart = apart;
        match self.points.back_mut() {
            Some(last) if now - last.ms < POINT_EVERY_MS => {
                *last = Point {
                    ms: last.ms,
                    ..point
                };
            }
            _ => self.points.push_back(point),
        }
        if self.points.len() > MAX_POINTS {
            self.points.pop_front();
        }
        self.lost.retain(|_, since| now - *since < FORGET_AFTER_MS);
        let (snapshot, lost) = (&self.snapshot, &self.lost);
        let listed = |node: &str| snapshot.server(node).is_some() || lost.contains_key(node);
        self.answered.retain(|node, _| listed(node));
        self.hosts.retain(|node, _| listed(node));
        self.traffic.retain(|(node, _), _| listed(node));
        // the monitor is no server, but its links stay as long as their server does
        self.links
            .retain(|(from, to), _| (from == MONITOR || listed(from)) && listed(to));
    }

    /// Record what changed from the snapshot shown to `next`.
    fn note_changes(&mut self, next: &Snapshot) {
        if self.snapshot.taken.is_none() {
            return; // the first one: nothing to compare with
        }
        let old = std::mem::take(&mut self.snapshot);
        for server in &old.servers {
            if next.server(&server.node).is_none() {
                self.lost.insert(server.node.clone(), format::now_ms());
                if server.info.is_some() {
                    self.note(EventKind::ServerDown, &server.node, "The server is gone");
                }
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
            match (before, server.info.is_some()) {
                (Some(before), true) => self.note_server_changes(before, server),
                (Some(_), false) if server.control_is_off() => {
                    let text = "The server now runs with its control service off";
                    self.note(EventKind::ServerDown, node, text);
                }
                (Some(_), false) => {
                    let error = server.error.clone().unwrap_or_default();
                    let text = format!("The server does not answer: {error}");
                    self.note(EventKind::ServerDown, node, text);
                }
                (None, true) => self.note(EventKind::ServerUp, node, "The server is up"),
                (None, false) => {}
            }
        }
        self.snapshot = old;
    }

    /// Record what changed on a server that answers.
    fn note_server_changes(&mut self, before: &ServerSnapshot, server: &ServerSnapshot) {
        // the lists of a server that answered in part are missing, not empty
        if before.error.is_some() || server.error.is_some() {
            return;
        }
        let node = server.node.as_str();
        let tids = |server: &ServerSnapshot| -> BTreeSet<i64> {
            server.clients.iter().map(|client| client.tid).collect()
        };
        let (old_clients, new_clients) = (tids(before), tids(server));
        for client in &server.clients {
            if !old_clients.contains(&client.tid) {
                let text = format!("{} ({})", client.app, client.tid);
                self.note(EventKind::Connected, node, text);
            }
        }
        for client in &before.clients {
            if !new_clients.contains(&client.tid) {
                let text = format!("{} ({})", client.app, client.tid);
                self.note(EventKind::Left, node, text);
            }
        }
        let ids = |server: &ServerSnapshot| -> BTreeSet<u64> {
            server.waiters.iter().map(|waiter| waiter.id).collect()
        };
        let (old_waiters, new_waiters) = (ids(before), ids(server));
        let what = |waiter: &Waiter| match &waiter.app {
            Some(app) => format!("{app}: {}", waiter.name),
            None => waiter.name.clone(),
        };
        for waiter in server.waiters.iter().filter(|w| w.kind == "waiter") {
            if !old_waiters.contains(&waiter.id) {
                self.note(EventKind::Blocked, node, what(waiter));
            }
        }
        for waiter in before.waiters.iter().filter(|w| w.kind == "waiter") {
            if !new_waiters.contains(&waiter.id) {
                let waited = format::duration(waiter.seconds);
                let text = format!("{} (after {waited})", what(waiter));
                self.note(EventKind::Unblocked, node, text);
            }
        }
        // the files are read less often than the rest
        if before.lists_taken.is_none() || before.lists_taken == server.lists_taken {
            return;
        }
        let committed = |server: &ServerSnapshot| -> BTreeSet<String> {
            let memory = server.files.memory.iter().filter(|file| file.committed);
            memory.map(|file| file.path.clone()).collect()
        };
        for path in committed(server).difference(&committed(before)) {
            self.note(EventKind::Committed, node, path.clone());
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::causes::tests::{client, server, waiter, world};
    use crate::model::{Peers, Ping, Probe};
    use std::time::SystemTime;

    pub fn state_with(snapshot: Snapshot) -> State {
        let mut state = State::new(Some(Duration::from_secs(30)), 1000);
        state.update(Update::Snapshot(Box::new(snapshot)));
        state
    }

    fn kinds(state: &State) -> Vec<EventKind> {
        state.events.iter().map(|event| event.kind).collect()
    }

    fn show(state: &mut State, snapshot: Snapshot) -> Option<Command> {
        state.update(Update::Snapshot(Box::new(snapshot)))
    }

    #[test]
    fn what_changes_is_an_event_and_a_lost_server_stays_listed() {
        let mut state = state_with(world());
        assert!(state.events.is_empty());
        let mut next = world();
        next.servers[0].lists_taken = Some(SystemTime::now() + Duration::from_secs(1));
        next.servers.pop();
        next.servers[0].clients.pop();
        next.servers[0].clients.push(client(12, "new", &[]));
        next.servers[0].waiters = vec![waiter(5, 12, "new", "/z")];
        next.servers[0].files.memory[0].committed = true;
        show(&mut state, next);
        use EventKind::*;
        assert_eq!(
            kinds(&state),
            [ServerDown, Connected, Left, Blocked, Unblocked, Committed]
        );
        assert!(state.lost.contains_key("b"));
        show(&mut state, world());
        assert!(state.lost.is_empty());
        assert!(kinds(&state).contains(&ServerUp));
    }

    #[test]
    fn a_server_that_answers_in_part_does_not_seem_to_lose_its_apps() {
        let mut state = state_with(world());
        let mut next = world();
        next.servers[0].clients.clear();
        next.servers[0].error = Some("CLIENTS: no answer".into());
        show(&mut state, next);
        assert!(state.events.is_empty());
    }

    #[test]
    fn a_file_that_is_written_has_a_speed() {
        let growth = Growth::first(100, 1_000).next(300, 3_000);
        assert_eq!((growth.per_second, growth.changed_ms), (100.0, 3_000));
        let still = growth.next(300, 5_000);
        assert_eq!((still.per_second, still.changed_ms), (0.0, 3_000));
        assert_eq!(still.next(10, 6_000).per_second, 0.0); // a file cut short does not grow
        assert_eq!(growth.next(300, 3_000), growth); // the same reading, seen again
    }

    #[test]
    fn the_traffic_of_a_connection_is_kept_from_its_first_byte() {
        let mut state = State::new(None, 0);
        let start = SystemTime::now();
        for (second, bytes) in [(0, 500), (2, 500), (4, 2500), (4, 2500), (6, 2500)] {
            let mut snapshot = world();
            let peer = serde_json::json!({"HostName": "b", "RxBytes": bytes, "TxBytes": 7});
            snapshot.servers[0].peers = Some(Peers {
                status: serde_json::json!({"Peer": {"k": peer}}),
                ..Default::default()
            });
            snapshot.servers[0].taken = Some(start + Duration::from_secs(second));
            state.update(Update::Snapshot(Box::new(snapshot)));
        }
        let points = &state.traffic[&("a".to_string(), "b".to_string())];
        let speeds: Vec<(i64, i64)> = points.iter().map(|p| (p.1, p.2)).collect();
        assert_eq!(speeds, [(1000, 0), (0, 0)]);
    }

    #[test]
    fn the_round_trips_are_measured_alone() {
        let mut state = State::new(Some(Duration::from_secs(30)), 1000);
        let Some(Command::Measure(measure)) = show(&mut state, world()) else {
            panic!("nothing is measured");
        };
        assert_eq!(measure.links, [("a".to_string(), "b".to_string())]);
        assert!(measure.bytes == 0 && !measure.asked);
        assert!(show(&mut state, world()).is_none()); // it goes on
        let done = Update::Measuring {
            done: 1,
            total: 1,
            link: Some(Box::new(Link {
                from: "a".into(),
                to: "b".into(),
                ..Default::default()
            })),
            next: None,
            asked: false,
        };
        state.update(done);
        assert!(state.events.is_empty());
        assert!(show(&mut state, world()).is_none()); // measured a moment ago
    }

    #[test]
    fn a_measure_that_is_asked_for_tells_how_far_it_is() {
        let mut state = state_with(world());
        assert!(state.measure(vec![("a".into(), "zzz".into())]).is_err());
        let command = state.measure(Vec::new()).unwrap();
        assert!(matches!(command, Command::Measure(m) if m.links.len() == 2 && m.asked));
        assert!(state.measure(Vec::new()).is_err()); // one at a time
        let step = |done, error: Option<&str>| Update::Measuring {
            done,
            total: 2,
            link: Some(Box::new(Link {
                from: "a".into(),
                to: "b".into(),
                error: error.map(str::to_string),
                ..Default::default()
            })),
            next: None,
            asked: true,
        };
        state.update(step(1, None));
        assert_eq!(state.measuring.as_ref().unwrap().done, 1);
        state.update(step(2, Some("lost")));
        assert!(state.measuring.is_none());
        assert!(state.events.back().unwrap().text.contains("1 of 2"));
    }

    #[test]
    fn the_monitor_measures_its_latency_to_the_servers_that_it_reaches_directly() {
        let mut snapshot = world();
        snapshot.servers[0].direct = true; // a, but not b, which a relays
        let mut state = state_with(snapshot.clone());
        let Command::Measure(asked) = state.measure(Vec::new()).unwrap() else {
            panic!("nothing is measured");
        };
        let monitor = (MONITOR.to_string(), "a".to_string());
        assert_eq!(asked.links[0], monitor); // first, as it is quick
        assert_eq!(asked.links.len(), 3);
        let mut state = State::new(Some(Duration::from_secs(30)), 1000);
        let Some(Command::Measure(alone)) = show(&mut state, snapshot) else {
            panic!("nothing is measured alone");
        };
        assert!(alone.links.contains(&monitor));
    }

    #[test]
    fn the_latency_of_the_monitor_is_measured_once_in_a_while() {
        let mut snapshot = world();
        snapshot.servers[0].direct = true;
        let mut state = State::new(Some(Duration::from_secs(30)), 1000);
        let Some(Command::Measure(first)) = show(&mut state, snapshot.clone()) else {
            panic!("nothing is measured");
        };
        let total = first.links.len();
        for (done, (from, to)) in first.links.iter().enumerate() {
            let link = Link {
                from: from.clone(),
                to: to.clone(),
                ping: Some(Ping::default()),
                ..Default::default()
            };
            state.update(Update::Measuring {
                done: done + 1,
                total,
                link: Some(Box::new(link)),
                next: None,
                asked: false,
            });
        }
        // the refreshes that follow measure nothing until the interval has gone
        for _ in 0..5 {
            assert!(show(&mut state, snapshot.clone()).is_none());
        }
        // then the monitor again, alone, before the links between the servers
        state.monitor_pinged = Instant::now().checked_sub(MONITOR_EVERY);
        let Some(Command::Measure(again)) = show(&mut state, snapshot) else {
            panic!("the monitor is not measured again");
        };
        assert_eq!(again.links, [(MONITOR.to_string(), "a".to_string())]);
    }

    #[test]
    fn a_latency_alone_keeps_the_bandwidth_of_before() {
        let mut state = state_with(world());
        let link = |probe: Option<f64>, error: Option<&str>| Link {
            from: "a".into(),
            to: "b".into(),
            ping: Some(Ping::default()),
            probe: probe.map(|mbit_s| Probe {
                mbit_s,
                ..Default::default()
            }),
            error: error.map(str::to_string),
        };
        state.record_link(link(Some(88.0), None));
        state.record_link(link(None, None));
        let record = &state.links[&("a".to_string(), "b".to_string())];
        assert_eq!(record.link.probe.as_ref().unwrap().mbit_s, 88.0);
        assert_eq!((record.trips.len(), record.rates.len()), (2, 1));
        state.record_link(link(None, Some("lost")));
        let record = &state.links[&("a".to_string(), "b".to_string())];
        assert!(record.link.probe.is_none());
    }

    #[test]
    fn two_servers_that_do_not_list_each_other_are_apart() {
        let lists = |nodes: &[&str]| {
            Some(Peers {
                nodes: nodes.iter().map(|node| node.to_string()).collect(),
                ..Default::default()
            })
        };
        let mut snapshot = world();
        snapshot.servers.push(server("c", vec![], vec![], "/c"));
        snapshot.servers[0].peers = lists(&["a", "b", "c"]);
        snapshot.servers[1].peers = lists(&["a", "b"]);
        snapshot.servers[2].peers = lists(&["a", "c"]);
        let state = state_with(snapshot);
        let apart: Vec<&(String, String)> = state.apart.keys().collect();
        assert_eq!(apart, [&("b".to_string(), "c".to_string())]);
    }
}
