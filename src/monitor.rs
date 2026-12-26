//! What the monitor knows of the servers, and how it asks them.
//!
//! The monitor connects to one or more endpoints. Each server it reaches tells it the other
//! servers of the workflow (PEERS), and relays the requests meant for them over the CAPIO backend:
//! a server that the monitor does not reach directly is asked through one that it does.

use std::collections::{BTreeMap, BTreeSet};
use std::io::ErrorKind;
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use anyhow::{Result, anyhow};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::headscale::HeadscaleNode;
use crate::model::{ClientEntry, Files, HistoryEntry, Info, Peers, Ping, Probe, Waiter};
use crate::protocol::{Client, Endpoint, Request};
use crate::refresher::GRACE;
use crate::tailnet::Progress;

/// Where the monitor connects, and with what token.
#[derive(Clone, Debug)]
pub struct Target {
    pub endpoint: Endpoint,
    pub token: Option<String>,
    /// It was found, not given: there may be no server there.
    pub found: bool,
}

/// What a server answered at one refresh.
#[derive(Clone, Debug, Default, Serialize)]
pub struct ServerSnapshot {
    pub node: String,
    /// The endpoint the monitor asked it through, and whether it is the server itself.
    pub via: String,
    pub direct: bool,
    pub info: Option<Info>,
    pub peers: Option<Peers>,
    pub clients: Vec<ClientEntry>,
    pub files: Files,
    pub waiters: Vec<Waiter>,
    pub history: Vec<HistoryEntry>,
    /// The requests that its version of CAPIO does not have.
    pub missing: BTreeSet<&'static str>,
    /// What went wrong, if the server did not answer every request.
    pub error: Option<String>,
    /// When its state was read, and when its files were.
    #[serde(skip)]
    pub taken: Option<SystemTime>,
    #[serde(skip)]
    pub lists_taken: Option<SystemTime>,
    /// How old its state may be before it is late.
    #[serde(skip)]
    pub late_after: Duration,
}

impl ServerSnapshot {
    /// Whether the server runs with its control service off: it only answers that.
    pub fn control_is_off(&self) -> bool {
        control_is_off(self.info.as_ref(), self.error.as_deref())
    }

    /// The thread ids of its apps.
    pub fn tids(&self) -> BTreeSet<i64> {
        self.clients.iter().map(|client| client.tid).collect()
    }
}

fn control_is_off(info: Option<&Info>, error: Option<&str>) -> bool {
    info.is_none() && error.is_some_and(|error| error.contains("control service is not enabled"))
}

/// What is read of a server at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// Its apps, waits and peers: small.
    State,
    /// Its files, which may be many, and the history of its apps.
    Lists,
}

/// What a server answered when a part of it was read. What is missing was not asked, or failed.
#[derive(Clone, Debug)]
pub struct Reading {
    pub node: String,
    pub part: Part,
    pub info: Option<Info>,
    pub peers: Option<Peers>,
    pub clients: Option<Vec<ClientEntry>>,
    pub waiters: Option<Vec<Waiter>>,
    pub files: Option<Files>,
    pub history: Option<Vec<HistoryEntry>>,
    /// As for a ServerSnapshot.
    pub missing: BTreeSet<&'static str>,
    pub error: Option<String>,
    /// When it ended, and how long it took.
    pub at: SystemTime,
    pub took: Duration,
}

impl Reading {
    pub fn new(node: &str, part: Part) -> Reading {
        Reading {
            node: node.to_string(),
            part,
            info: None,
            peers: None,
            clients: None,
            waiters: None,
            files: None,
            history: None,
            missing: BTreeSet::new(),
            error: None,
            at: SystemTime::now(),
            took: Duration::ZERO,
        }
    }

    /// As for a ServerSnapshot.
    pub fn control_is_off(&self) -> bool {
        control_is_off(self.info.as_ref(), self.error.as_deref())
    }
}

/// How a server is reached: the endpoint, and whether it is the server itself or one that relays.
#[derive(Clone, Debug)]
pub struct Route {
    pub node: String,
    pub target: Target,
    pub direct: bool,
}

/// What every server answered at one refresh.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Snapshot {
    pub servers: Vec<ServerSnapshot>,
    /// The nodes of Headscale, when the monitor reads them.
    pub headscale: Vec<HeadscaleNode>,
    /// The endpoints that could not be reached.
    pub unreachable: Vec<String>,
    /// No server was given or found: there is nowhere to connect.
    #[serde(skip)]
    pub nowhere: bool,
    /// How far the node of the monitor is, if the servers are in a tailnet.
    #[serde(skip)]
    pub tailnet: Option<Progress>,
    #[serde(skip)]
    pub taken: Option<SystemTime>,
}

impl Snapshot {
    /// The server `node`, if it answered.
    pub fn server(&self, node: &str) -> Option<&ServerSnapshot> {
        self.servers.iter().find(|server| server.node == node)
    }
}

/// The end of the links that this monitor measures itself, to the servers that it reaches directly.
pub const MONITOR: &str = "monitor";

/// The link from one server to another, as `from` measures it over the backend.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Link {
    pub from: String,
    pub to: String,
    pub ping: Option<Ping>,
    pub probe: Option<Probe>,
    pub error: Option<String>,
}

/// A connection, and the servers reached through it.
struct Connection {
    target: Target,
    client: Option<Client>,
    error: Option<String>,
    /// The server it was last connected to.
    node: Option<String>,
    /// Since when it is silent, if it is: neither closed nor refused.
    silent: Option<Instant>,
}

impl Connection {
    fn new(target: Target) -> Connection {
        Connection {
            target,
            client: None,
            error: None,
            node: None,
            silent: None,
        }
    }

    fn open(&mut self, timeout: Duration) {
        let Target {
            endpoint, token, ..
        } = &self.target;
        match Client::connect(endpoint, token.as_deref(), timeout) {
            Ok(client) => {
                self.node = Some(client.node.clone());
                self.client = Some(client);
                self.error = None;
                self.silent = None;
            }
            Err(error) => self.fail(&error),
        }
    }

    /// The connection failed: it is closed, to be opened again.
    fn fail(&mut self, error: &anyhow::Error) {
        self.client = None;
        self.error = Some(format!("{error:#}"));
        self.silent = is_silence(error).then(|| self.silent.unwrap_or_else(Instant::now));
    }
}

/// Whether `error` is the answer of a server that does not have the request.
fn is_missing(error: &anyhow::Error) -> bool {
    error.to_string().ends_with("invalid request code")
}

/// Whether `error` is that no answer came in time.
fn is_silence(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| {
        cause.downcast_ref::<std::io::Error>().is_some_and(|error| {
            matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut)
        })
    })
}

/// The servers of a workflow, and the connections to them.
pub struct Monitor {
    connections: Vec<Connection>,
    timeout: Duration,
    /// For each node, the connection that reaches it: itself if it is one, else one that relays.
    routes: BTreeMap<String, usize>,
}

impl Monitor {
    /// A monitor of the servers at `targets`; a request waits at most `timeout`.
    pub fn new(targets: Vec<Target>, timeout: Duration) -> Monitor {
        Monitor {
            connections: targets.into_iter().map(Connection::new).collect(),
            timeout,
            routes: BTreeMap::new(),
        }
    }

    /// Watch the servers at `targets`: the connections to the ones watched already are kept.
    pub fn set_targets(&mut self, targets: Vec<Target>) {
        let watched = |c: &Connection| targets.iter().any(|t| t.endpoint == c.target.endpoint);
        if self.connections.len() == targets.len() && self.connections.iter().all(watched) {
            return;
        }
        self.connections.retain(watched);
        self.routes.clear(); // they are positions among the connections
        for target in targets {
            if !self
                .connections
                .iter()
                .any(|c| c.target.endpoint == target.endpoint)
            {
                self.connections.push(Connection::new(target));
            }
        }
    }

    /// Connect again to the endpoints that are not connected.
    fn connect(&mut self) {
        let timeout = self.timeout;
        // at the same time: a machine that is silent does not hold up the others
        thread::scope(|scope| {
            for connection in &mut self.connections {
                if connection.client.is_none() {
                    scope.spawn(move || connection.open(timeout));
                }
            }
        });
    }

    /// Find every node, and the connection that reaches it.
    pub fn route(&mut self) {
        if !self.try_route() {
            self.try_route(); // a server restarted: the connection to it is opened again
        }
    }

    /// As `route`, once: whether no connection turned out to be closed.
    fn try_route(&mut self) -> bool {
        self.connect();
        let mut routes = BTreeMap::new();
        // a node reached directly is asked directly
        for (index, connection) in self.connections.iter().enumerate() {
            if let Some(client) = &connection.client {
                routes.entry(client.node.clone()).or_insert(index);
            }
        }
        let direct: Vec<usize> = routes.values().copied().collect();
        let mut kept: Vec<usize> = Vec::new();
        for index in &direct {
            let peers = self.ask_on(*index, "", Request::Peers, "");
            match peers.and_then(|v| Ok(serde_json::from_value::<Peers>(v)?)) {
                Ok(peers) => {
                    for node in peers.nodes {
                        routes.entry(node).or_insert(*index);
                    }
                }
                Err(_) if self.is_connected(*index) => kept.push(*index),
                Err(_) => {}
            }
        }
        // a server that is silent for a moment did not lose the others
        let silent = |c: &Connection| c.silent.is_some_and(|since| since.elapsed() < GRACE);
        for (node, index) in std::mem::take(&mut self.routes) {
            if kept.contains(&index) || silent(&self.connections[index]) {
                routes.entry(node).or_insert(index);
            }
        }
        self.routes = routes;
        let mut asked = direct.into_iter().map(|index| &self.connections[index]);
        asked.all(|connection| connection.client.is_some() || connection.silent.is_some())
    }

    /// How each server that is known is reached.
    pub fn routes(&self) -> Vec<Route> {
        let routes = self.routes.iter().map(|(node, index)| {
            let connection = &self.connections[*index];
            Route {
                node: node.clone(),
                target: connection.target.clone(),
                direct: connection.node.as_ref() == Some(node),
            }
        });
        routes.collect()
    }

    /// Ask on connection `index`; a connection that fails is closed, to be opened again.
    fn ask_on(
        &mut self,
        index: usize,
        target: &str,
        request: Request,
        args: &str,
    ) -> Result<Value> {
        let connection = &mut self.connections[index];
        let client = connection
            .client
            .as_mut()
            .ok_or_else(|| anyhow!("not connected to {}", connection.target.endpoint))?;
        match client.reply(request, target, args) {
            Ok(reply) => reply.into_data(),
            Err(error) => {
                connection.fail(&error);
                Err(error)
            }
        }
    }

    /// The endpoints that could not be reached, and why. The ones that were found and never
    /// answered may have no server: they only count while no server is known.
    pub fn errors(&self) -> Vec<String> {
        let known = self.connections.iter().any(|c| c.node.is_some());
        let counts = |c: &&Connection| !known || c.node.is_some() || !c.target.found;
        self.connections
            .iter()
            .filter(counts)
            .filter_map(|connection| {
                let error = connection.error.as_ref()?;
                Some(format!("{}: {error}", connection.target.endpoint))
            })
            .collect()
    }

    /// The nodes known at the last refresh.
    pub fn nodes(&self) -> Vec<String> {
        self.routes.keys().cloned().collect()
    }

    /// Whether the server of connection `index` is connected.
    fn is_connected(&self, index: usize) -> bool {
        self.connections[index].client.is_some()
    }

    /// Run `request` on the server `node`, directly or through a server that relays it. When the
    /// connection turns out to be closed, as after a restart of the server, it is opened again and
    /// the request is sent once more.
    pub fn request(&mut self, node: &str, request: Request, args: &str) -> Result<Value> {
        let route = self.routes.get(node).copied();
        if !route.is_some_and(|index| self.is_connected(index)) {
            self.route();
        }
        match self.request_once(node, request, args) {
            Err(error) if self.was_closed(node, &error) => {
                self.route();
                self.request_once(node, request, args)
            }
            result => result,
        }
    }

    /// Whether `error` comes from a connection that was closed. After a silence, instead, the
    /// server may still be at work on the request: it is not to be sent twice.
    fn was_closed(&self, node: &str, error: &anyhow::Error) -> bool {
        let closed = |index: &usize| !self.is_connected(*index);
        !is_silence(error) && self.routes.get(node).is_some_and(closed)
    }

    fn request_once(&mut self, node: &str, request: Request, args: &str) -> Result<Value> {
        let index = *self
            .routes
            .get(node)
            .ok_or_else(|| anyhow!("no server named {node} is known"))?;
        let direct = self.connections[index]
            .client
            .as_ref()
            .is_some_and(|client| client.node == node);
        self.ask_on(index, if direct { "" } else { node }, request, args)
    }

    /// Ask `node` and read its reply; what goes wrong is added to `errors`, and a request that it
    /// does not have to `missing`.
    fn ask<T: DeserializeOwned>(
        &mut self,
        node: &str,
        request: Request,
        (errors, missing): (&mut Vec<String>, &mut BTreeSet<&'static str>),
    ) -> Option<T> {
        let reply = self
            .request(node, request, "")
            .and_then(|value| Ok(serde_json::from_value(value)?));
        match reply {
            Ok(reply) => Some(reply),
            Err(error) if is_missing(&error) => {
                missing.insert(request.name());
                None
            }
            Err(error) => {
                errors.push(format!("{}: {error:#}", request.name()));
                None
            }
        }
    }

    /// Read a part of `node`. The history is asked with the state only when the apps are not the
    /// `known` ones any more.
    pub fn read(&mut self, node: &str, part: Part, known: Option<&BTreeSet<i64>>) -> Reading {
        let begin = Instant::now();
        let mut reading = Reading::new(node, part);
        let mut errors = Vec::new();
        if part == Part::State {
            reading.info = self.ask(node, Request::Info, (&mut errors, &mut reading.missing));
            // one that does not answer this is not asked the rest: each costs a whole timeout
            if reading.info.is_some() {
                reading.peers = self.ask(node, Request::Peers, (&mut errors, &mut reading.missing));
                reading.clients =
                    self.ask(node, Request::Clients, (&mut errors, &mut reading.missing));
                reading.waiters =
                    self.ask(node, Request::Waiters, (&mut errors, &mut reading.missing));
                let tids = |clients: &Vec<ClientEntry>| -> BTreeSet<i64> {
                    clients.iter().map(|client| client.tid).collect()
                };
                let now = reading.clients.as_ref().map(tids);
                if known.is_some() && now.is_some() && known != now.as_ref() {
                    reading.history =
                        self.ask(node, Request::History, (&mut errors, &mut reading.missing));
                }
            }
        } else {
            reading.files = self.ask(node, Request::Files, (&mut errors, &mut reading.missing));
            reading.history = self.ask(node, Request::History, (&mut errors, &mut reading.missing));
        }
        reading.error = (!errors.is_empty()).then(|| errors.join("; "));
        reading.at = SystemTime::now();
        reading.took = begin.elapsed();
        reading
    }

    /// Ask every server what it holds, one after the other.
    pub fn snapshot(&mut self) -> Snapshot {
        self.route();
        let mut snapshot = Snapshot {
            unreachable: self.errors(),
            ..Default::default()
        };
        for route in self.routes() {
            let state = self.read(&route.node, Part::State, None);
            let lists = match state.info {
                Some(_) => self.read(&route.node, Part::Lists, None),
                None => Reading::new(&route.node, Part::Lists),
            };
            let errors: Vec<String> = [state.error, lists.error].into_iter().flatten().collect();
            snapshot.servers.push(ServerSnapshot {
                via: route.target.endpoint.to_string(),
                direct: route.direct,
                info: state.info,
                peers: state.peers,
                clients: state.clients.unwrap_or_default(),
                waiters: state.waiters.unwrap_or_default(),
                files: lists.files.unwrap_or_default(),
                history: lists.history.unwrap_or_default(),
                missing: &state.missing | &lists.missing,
                error: (!errors.is_empty()).then(|| errors.join("; ")),
                taken: Some(state.at),
                lists_taken: Some(lists.at),
                node: route.node,
                ..Default::default()
            });
        }
        snapshot.taken = Some(SystemTime::now());
        snapshot
    }

    /// Measure every link between the `nodes`: `rounds` pings and a probe of `bytes` (none if 0).
    pub fn measure(&mut self, nodes: &[String], rounds: u32, bytes: u64) -> Vec<Link> {
        let mut links = Vec::new();
        for from in nodes {
            for to in nodes {
                if from != to {
                    links.push(self.measure_link(from, to, rounds, bytes));
                }
            }
        }
        links
    }

    /// Measure the link from `from` to `to`.
    /// The latency from this monitor to `node`: `rounds` HELLO, which a server answers at once, timed
    /// here. A link from [`MONITOR`], without a probe: the bandwidth is that between the servers.
    pub fn measure_monitor(&mut self, node: &str, rounds: u32) -> Link {
        let mut link = Link {
            from: MONITOR.to_string(),
            to: node.to_string(),
            ..Default::default()
        };
        // the first one may connect, which is not the latency
        if let Err(error) = self.request(node, Request::Hello, "") {
            link.error = Some(format!("{error:#}"));
            return link;
        }
        let mut trips = Vec::new();
        for _ in 0..rounds.max(1) {
            let started = Instant::now();
            match self.request(node, Request::Hello, "") {
                Ok(_) => trips.push(started.elapsed().as_secs_f64() * 1e6),
                Err(error) => {
                    link.error = Some(format!("{error:#}"));
                    return link;
                }
            }
        }
        trips.sort_by(f64::total_cmp);
        link.ping = Some(Ping {
            to: node.to_string(),
            rounds: trips.len() as i64,
            rtt_us_min: trips[0],
            rtt_us_median: trips[trips.len() / 2],
            rtt_us_avg: trips.iter().sum::<f64>() / trips.len() as f64,
            rtt_us_max: trips[trips.len() - 1],
        });
        link
    }

    pub fn measure_link(&mut self, from: &str, to: &str, rounds: u32, bytes: u64) -> Link {
        let mut link = Link {
            from: from.to_string(),
            to: to.to_string(),
            ..Default::default()
        };
        match self.request(from, Request::Ping, &format!("{to} {rounds}")) {
            Ok(ping) => link.ping = serde_json::from_value(ping).ok(),
            Err(error) if is_missing(&error) => return link, // it cannot be measured
            Err(error) => link.error = Some(format!("{error:#}")),
        }
        if bytes > 0 && link.error.is_none() {
            match self.request(from, Request::Probe, &format!("{to} {bytes}")) {
                Ok(probe) => link.probe = serde_json::from_value(probe).ok(),
                Err(error) => link.error = Some(format!("{error:#}")),
            }
        }
        link
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::{Arc, Mutex};

    /// Read a message as MTCL sends it over TCP: its size, 8 bytes in network order, then its bytes.
    /// None at the end.
    fn read_message(stream: &mut TcpStream) -> Option<Vec<u8>> {
        let mut size = [0u8; 8];
        stream.read_exact(&mut size).ok()?;
        let mut message = vec![0u8; usize::try_from(u64::from_be_bytes(size)).unwrap()];
        stream.read_exact(&mut message).ok()?;
        Some(message).filter(|message| !message.is_empty())
    }

    fn write_message(stream: &mut TcpStream, message: &[u8]) {
        let mut bytes = (message.len() as u64).to_be_bytes().to_vec();
        bytes.extend(message);
        let _ = stream.write_all(&bytes); // the monitor may be gone
    }

    /// What a monitor sends first: the handshake of MTCL, the size of its name, and its name.
    fn read_handshake(stream: &mut TcpStream) -> Option<()> {
        read_message(stream)?;
        let size = usize::from_ne_bytes(read_message(stream)?.try_into().unwrap());
        let name = String::from_utf8(read_message(stream)?).unwrap();
        assert!(name.starts_with("monitor:") && name.len() == size);
        Some(())
    }

    /// A listener on this machine, and where it is.
    fn listener() -> (TcpListener, Endpoint) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        (listener, Endpoint::Mtcl(address.to_string()))
    }

    /// A fake CAPIO server: node `node`, which also answers for `peers` as if it
    /// relayed to them. It records the requests it gets.
    pub struct FakeServer {
        pub endpoint: Endpoint,
        pub requests: Arc<Mutex<Vec<String>>>,
    }

    impl FakeServer {
        pub fn start(node: &'static str, peers: &'static [&'static str]) -> FakeServer {
            let (listener, endpoint) = listener();
            let requests = Arc::new(Mutex::new(Vec::new()));
            let seen = requests.clone();
            thread::spawn(move || {
                for stream in listener.incoming() {
                    let mut stream = stream.unwrap();
                    let seen = seen.clone();
                    thread::spawn(move || {
                        if read_handshake(&mut stream).is_none() {
                            return;
                        }
                        while let Some(frame) = read_message(&mut stream) {
                            let text = String::from_utf8(frame).unwrap();
                            seen.lock().unwrap().push(text.clone());
                            let reply = Self::answer(node, peers, &text);
                            write_message(&mut stream, reply.to_string().as_bytes());
                        }
                    });
                }
            });
            FakeServer { endpoint, requests }
        }

        fn answer(node: &str, peers: &[&str], text: &str) -> Value {
            let mut words = text.splitn(3, ' ');
            let code: usize = words.next().unwrap().parse().unwrap();
            let target = words.next().unwrap_or(".");
            let args = words.next().unwrap_or("");
            let who = if target == "." { node } else { target };
            if target != "." && !peers.contains(&target) {
                return serde_json::json!({"ok": false, "node": node,
                                          "error": format!("{target} did not answer")});
            }
            let data = match Request::parse(&code.to_string()).unwrap() {
                Request::Hello => serde_json::json!({"protocol": 1, "version": "2.0.0"}),
                Request::Info => serde_json::json!({"version": "2.0.0", "backend": "mtcl",
                    "workflow": "wf", "uptime_s": 12.5, "clients": 1, "files": 1, "waiters": 1}),
                Request::Peers => {
                    let mut nodes: Vec<&str> = peers.to_vec();
                    nodes.push(node);
                    serde_json::json!({"backend": "mtcl", "nodes": nodes, "status": null})
                }
                Request::Clients => serde_json::json!([{"tid": 10, "pid": 10,
                    "app": format!("app-{who}"), "variant": "memory",
                    "produced": ["/out"]}]),
                Request::Files => serde_json::json!({"memory": [{"path": "/out", "size": 5,
                    "stored": 5, "committed": false, "home": who, "open": []}], "fs": [],
                    "truncated": false}),
                Request::Waiters => serde_json::json!([{"id": 3, "kind": "waiter",
                    "name": "open of /in by 10: its creation", "seconds": 2.0, "client": 10,
                    "app": format!("app-{who}"), "releasable": true, "released": false}]),
                Request::History => serde_json::json!([{"tid": 10, "pid": 10,
                    "app": format!("app-{who}"), "variant": "memory",
                    "connected_ms": 1000, "disconnected_ms": null}]),
                Request::Ping => serde_json::json!({"to": args.split(' ').next(), "rounds": 2,
                    "rtt_us_min": 100.0, "rtt_us_median": 150.0, "rtt_us_avg": 150.0,
                    "rtt_us_max": 200.0}),
                Request::Probe => serde_json::json!({"to": args.split(' ').next(),
                    "bytes": 1000, "seconds": 0.001, "rtt_us": 150.0, "mbit_s": 8.0}),
                Request::Commit => serde_json::json!({"path": args, "held": true}),
                Request::Release => serde_json::json!({"released": 3}),
                Request::Config => serde_json::json!({"capio.control.token": "<hidden>"}),
                Request::Read => {
                    crate::content::tests::read("what it holds, città".as_bytes(), 0..0, args)
                }
            };
            serde_json::json!({"ok": true, "node": who, "data": data})
        }

        pub fn target(&self) -> Target {
            Target {
                endpoint: self.endpoint.clone(),
                token: None,
                found: false,
            }
        }
    }

    #[test]
    fn a_snapshot_reaches_the_servers_through_the_one_connected() {
        let server = FakeServer::start("a", &["b"]);
        let mut monitor = Monitor::new(vec![server.target()], Duration::from_secs(5));
        let snapshot = monitor.snapshot();
        assert_eq!(monitor.nodes(), vec!["a".to_string(), "b".to_string()]);
        assert_eq!(snapshot.servers.len(), 2);
        let a = snapshot.server("a").unwrap();
        let b = snapshot.server("b").unwrap();
        assert!(a.direct);
        assert!(!b.direct);
        assert_eq!(b.clients[0].app, "app-b");
        assert_eq!(b.clients[0].variant, "memory");
        assert_eq!(b.files.memory[0].home, "b");
        assert_eq!(b.waiters[0].id, 3);
        assert_eq!(b.history.len(), 1);
        assert!(a.error.is_none(), "{:?}", a.error);
        // b is asked through a, with b as the target
        assert!(server.requests.lock().unwrap().iter().any(|r| r == "3 b"));
    }

    /// A server that closes each connection after some requests, as one that restarts.
    #[test]
    fn a_request_goes_through_after_the_server_restarted() {
        let (listener, endpoint) = listener();
        let releases = Arc::new(Mutex::new(0));
        let seen = releases.clone();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let _ = read_handshake(&mut stream);
                // HELLO, INFO and PEERS when it connects, then one request
                for _ in 0..4 {
                    let Some(frame) = read_message(&mut stream) else {
                        break;
                    };
                    let text = String::from_utf8(frame).unwrap();
                    *seen.lock().unwrap() += usize::from(text.starts_with("9 "));
                    let reply = FakeServer::answer("a", &[], &text);
                    write_message(&mut stream, reply.to_string().as_bytes());
                }
            }
        });
        let target = Target {
            endpoint,
            token: None,
            found: false,
        };
        let mut monitor = Monitor::new(vec![target], Duration::from_secs(5));
        for count in 1..=4 {
            monitor.request("a", Request::Release, "3").unwrap();
            assert_eq!(*releases.lock().unwrap(), count); // sent once each
        }
    }

    #[test]
    fn the_targets_can_change_while_it_runs() {
        let (one, two) = (FakeServer::start("a", &[]), FakeServer::start("b", &[]));
        let mut monitor = Monitor::new(vec![one.target()], Duration::from_secs(5));
        assert_eq!(monitor.snapshot().servers[0].node, "a");
        monitor.set_targets(vec![two.target()]);
        assert_eq!(monitor.snapshot().servers[0].node, "b");
        monitor.set_targets(vec![two.target(), one.target()]);
        assert_eq!(monitor.snapshot().servers.len(), 2);
        monitor.set_targets(Vec::new());
        assert!(monitor.snapshot().servers.is_empty());
    }

    #[test]
    fn links_are_measured_from_each_server_to_each_other() {
        let server = FakeServer::start("a", &["b"]);
        let mut monitor = Monitor::new(vec![server.target()], Duration::from_secs(5));
        monitor.snapshot();
        let links = monitor.measure(&monitor.nodes(), 2, 1000);
        assert_eq!(links.len(), 2);
        assert_eq!(links[0].from, "a");
        assert_eq!(links[0].to, "b");
        assert_eq!(links[0].ping.as_ref().unwrap().rtt_us_median, 150.0);
        assert_eq!(links[1].probe.as_ref().unwrap().mbit_s, 8.0);
        let requests = server.requests.lock().unwrap();
        assert!(requests.iter().any(|r| r == "6 . b 2"));
        assert!(requests.iter().any(|r| r == "7 b a 1000"));
    }

    #[test]
    fn the_monitor_times_its_own_round_trips_to_a_server() {
        let server = FakeServer::start("a", &[]);
        let mut monitor = Monitor::new(vec![server.target()], Duration::from_secs(5));
        monitor.snapshot();
        let link = monitor.measure_monitor("a", 3);
        assert_eq!((link.from.as_str(), link.to.as_str()), (MONITOR, "a"));
        let ping = link.ping.expect("a latency");
        assert_eq!(ping.rounds, 3);
        assert!(ping.rtt_us_min > 0.0 && ping.rtt_us_min <= ping.rtt_us_median);
        assert!(ping.rtt_us_median <= ping.rtt_us_max);
        assert!(link.probe.is_none()); // the bandwidth is that between the servers
        let failed = monitor.measure_monitor("nobody", 3);
        assert!(failed.error.is_some() && failed.ping.is_none());
    }

    #[test]
    fn a_command_goes_to_its_server_and_an_unknown_one_fails() {
        let server = FakeServer::start("a", &["b"]);
        let mut monitor = Monitor::new(vec![server.target()], Duration::from_secs(5));
        let reply = monitor.request("b", Request::Release, "3").unwrap();
        assert_eq!(reply["released"], 3);
        assert!(monitor.request("zzz", Request::Info, "").is_err());
        assert!(server.requests.lock().unwrap().iter().any(|r| r == "9 b 3"));
    }

    #[test]
    fn an_endpoint_that_does_not_answer_is_reported() {
        let server = FakeServer::start("a", &[]);
        let target = |endpoint, found| Target {
            endpoint,
            token: None,
            found,
        };
        let closed = target(listener().1, false); // it is closed at once
        let laptop = target(Endpoint::Tailnet("laptop".into(), 1), true);
        let targets = vec![closed.clone(), laptop];
        let mut monitor = Monitor::new(targets.clone(), Duration::from_secs(5));
        let snapshot = monitor.snapshot();
        assert!(snapshot.servers.is_empty());
        assert_eq!(snapshot.unreachable.len(), 2);
        // a machine of the tailnet need not be a server, once there is one
        monitor.set_targets([targets, vec![server.target()]].concat());
        assert_eq!(monitor.connections.len(), 3);
        let snapshot = monitor.snapshot();
        assert_eq!(snapshot.servers.len(), 1);
        assert_eq!(snapshot.unreachable.len(), 1);
        assert!(snapshot.unreachable[0].starts_with(&closed.endpoint.to_string()));
    }
}
