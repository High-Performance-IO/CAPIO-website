//! The threads that ask the servers, so that the page never waits for them.
//!
//! Each has its own connections: some refresh (`refresher.rs`), one runs the requests that change a
//! server, one runs those that only read, one measures the links. A slow measure or a server that
//! does not answer therefore holds up neither the refresh nor a release.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use serde_json::Value;
use tokio::sync::oneshot;

use crate::config::CapioConfig;
use crate::discover::{self, Instance};
use crate::headscale::{Headscale, HeadscaleNode};
use crate::launch::{self, CONTROL_ON};
use crate::monitor::{Link, Monitor, Snapshot, Target};
use crate::protocol::{Endpoint, Request};
use crate::refresher::{self, Found, Message, Refresher};

/// Where the poller reads the nodes of Headscale, to reach every server inside the tailnet.
#[derive(Clone, Debug)]
pub struct HeadscaleSource {
    pub api: Headscale,
    pub tag: String,
    /// The port of the control service in the tailnet: 0 to only list the nodes.
    pub port: u16,
    pub token: Option<String>,
}

/// The reply to a request: the JSON that the server sent, or what went wrong.
pub type Answer = Result<Value, String>;

/// A request for one server, and who waits for its reply.
#[derive(Debug)]
pub struct Run {
    pub node: String,
    pub request: Request,
    pub args: String,
    pub answer: oneshot::Sender<Answer>,
}

/// The links to measure.
#[derive(Clone, Debug, PartialEq)]
pub struct Measure {
    /// The links, by the server that measures and the one at the other end.
    pub links: Vec<(String, String)>,
    /// How many round trips each ping has.
    pub rounds: u32,
    /// How many bytes the probe of the bandwidth sends; 0 to measure the latency alone.
    pub bytes: u64,
    /// Whether the user asked for it. The others start by themselves, show no progress, and give way
    /// to one that the user asks for.
    pub asked: bool,
}

/// What the page asks the poller.
#[derive(Debug)]
pub enum Command {
    /// Refresh now.
    Refresh,
    Measure(Measure),
    Run(Run),
    /// Connect to the server that listens on this socket, one of those that run on this machine.
    Choose(PathBuf),
    /// Read this configuration with this capio_server, and connect where it says. The answer is
    /// where that is.
    Locate {
        server: PathBuf,
        config: PathBuf,
        answer: oneshot::Sender<Result<String, String>>,
    },
    /// Start this capio_server with this configuration, and connect to it. The answer tells what was
    /// started.
    Start {
        server: PathBuf,
        config: PathBuf,
        answer: oneshot::Sender<Result<String, String>>,
    },
}

/// What the poller tells the state of the dashboard.
#[derive(Clone, Debug)]
pub enum Update {
    Snapshot(Box<Snapshot>),
    /// The measure of the links goes on: how many are done, of how many.
    Measuring {
        done: usize,
        total: usize,
        /// The one that was measured.
        link: Option<Box<Link>>,
        /// The one that is being measured.
        next: Option<(String, String)>,
        asked: bool,
    },
    /// The server that was started here has stopped: how.
    Stopped(String),
    /// Something went wrong outside a request.
    Problem(String),
}

/// Which servers the poller connects to.
#[derive(Clone, Debug)]
pub enum Watch {
    /// The ones at these endpoints.
    These(Vec<Target>),
    /// The one that runs on this machine, whenever there is one, with this token.
    Running(Option<String>),
}

/// The servers to connect to, by where the monitor knows them from.
#[derive(Debug, Default)]
struct Known {
    given: Vec<Target>,
    local: Option<Target>,
    tailnet: Vec<Target>,
}

impl Known {
    fn all(&self) -> Vec<Target> {
        let mut all: Vec<Target> = Vec::new();
        for target in self.given.iter().chain(&self.local).chain(&self.tailnet) {
            if !all.iter().any(|t| t.endpoint == target.endpoint) {
                all.push(target.clone());
            }
        }
        all
    }
}

type Targets = Arc<Mutex<Known>>;

/// How often the machines of the tailnet are read from Headscale: they change rarely.
const HEADSCALE_EVERY: Duration = Duration::from_secs(15);

/// The longest pause between two looks for the servers, unless the interval is longer.
const FIND_AT_MOST: Duration = Duration::from_secs(8);

/// The threads that ask the servers. They end with the process: none is waited for, because it
/// may be waiting for a server that is down.
pub struct Poller {
    refresh: Sender<Message>,
    /// Wakes the thread that looks for the servers.
    look: Sender<()>,
    changes: Sender<Run>,
    reads: Sender<Run>,
    measures: Sender<Measure>,
    targets: Targets,
    token: Option<String>,
    updates: Sender<Update>,
}

impl Poller {
    /// Refresh every `interval`, or less often the servers that answer slowly, and send what the servers answer to `updates`.
    pub fn start(
        watch: Watch,
        headscale: Option<HeadscaleSource>,
        interval: Duration,
        timeout: Duration,
        updates: Sender<Update>,
    ) -> Poller {
        let (given, running) = match watch {
            Watch::These(targets) => (targets, None),
            Watch::Running(token) => (Vec::new(), Some(token)),
        };
        let token = running.clone().flatten();
        let targets: Targets = Arc::new(Mutex::new(Known {
            given,
            ..Default::default()
        }));
        let (refresh, messages) = mpsc::channel();
        let (look, look_rx) = mpsc::channel();
        let (changes, changes_rx) = mpsc::channel();
        let (reads, reads_rx) = mpsc::channel();
        let (measures, measures_rx) = mpsc::channel();
        {
            let (targets, found, updates) = (targets.clone(), refresh.clone(), updates.clone());
            thread::spawn(move || {
                Self::finder(
                    running.as_ref(),
                    &targets,
                    headscale,
                    interval,
                    timeout,
                    &look_rx,
                    &found,
                    &updates,
                )
            });
        }
        {
            let (sender, updates) = (refresh.clone(), updates.clone());
            thread::spawn(move || {
                Refresher::run(interval, timeout, &messages, &sender, &updates);
            });
        }
        for runs in [changes_rx, reads_rx] {
            let (targets, refresh) = (targets.clone(), refresh.clone());
            thread::spawn(move || Self::runner(&targets, timeout, &runs, &refresh));
        }
        {
            let (targets, updates) = (targets.clone(), updates.clone());
            thread::spawn(move || Self::measurer(&targets, timeout, &measures_rx, &updates));
        }
        Poller {
            refresh,
            look,
            changes,
            reads,
            measures,
            targets,
            token,
            updates,
        }
    }

    /// Give `command` to the thread that runs it.
    pub fn send(&self, command: Command) {
        // a thread that ended has nobody to answer to
        let _ = match command {
            Command::Refresh => {
                self.look.send(()).is_ok() && self.refresh.send(Message::Refresh(None)).is_ok()
            }
            Command::Run(run) if run.request.changes_state() => self.changes.send(run).is_ok(),
            Command::Run(run) => self.reads.send(run).is_ok(),
            Command::Measure(measure) => self.measures.send(measure).is_ok(),
            Command::Choose(socket) => {
                if let Ok(mut known) = self.targets.lock() {
                    known.given.clear();
                    known.local = Some(Target {
                        endpoint: Endpoint::Unix(socket),
                        token: self.token.clone(),
                    });
                }
                self.look.send(()).is_ok()
            }
            Command::Locate {
                server,
                config,
                answer,
            } => {
                self.locate(server, config, answer);
                true
            }
            Command::Start {
                server,
                config,
                answer,
            } => {
                self.start_server(server, config, answer);
                true
            }
        };
    }

    /// Read `config` with `server`, in a thread of its own, and connect where it says.
    fn locate(
        &self,
        server: PathBuf,
        config: PathBuf,
        answer: oneshot::Sender<Result<String, String>>,
    ) {
        let targets = self.targets.clone();
        let (token, look) = (self.token.clone(), self.look.clone());
        thread::spawn(move || {
            let result = Self::read(&server, &config, &[], token)
                .map(|found| Self::go_to(&targets, found))
                .map_err(|error| format!("{}: {error:#}", config.display()));
            let _ = answer.send(result); // whoever asked may have left
            let _ = look.send(());
        });
    }

    /// Start `server` with `config`, connect to it, and tell when it stops, in a thread of its own.
    fn start_server(
        &self,
        server: PathBuf,
        config: PathBuf,
        answer: oneshot::Sender<Result<String, String>>,
    ) {
        let (targets, updates) = (self.targets.clone(), self.updates.clone());
        let (token, look) = (self.token.clone(), self.look.clone());
        thread::spawn(move || {
            let started = Self::read(&server, &config, &[CONTROL_ON.to_string()], token)
                .with_context(|| config.display().to_string())
                .and_then(|found| {
                    let (logs, running) = (launch::log_directory(), discover::instances());
                    let launched = launch::launch(&server, &config, &logs, &running)?;
                    Self::go_to(&targets, found);
                    Ok(launched)
                });
            let (result, launched) = match started {
                Ok(launched) => {
                    let (pid, log) = (launched.pid(), launched.log.display());
                    let text = format!("Started capio_server (pid {pid}). Its output is in {log}");
                    (Ok(text), Some(launched))
                }
                Err(error) => (Err(format!("{error:#}")), None),
            };
            let _ = answer.send(result);
            let _ = look.send(());
            if let Some(launched) = launched {
                let _ = updates.send(Update::Stopped(launched.wait()));
            }
        });
    }

    /// Where the servers of `config` listen, and their token.
    fn read(
        server: &Path,
        config: &Path,
        overrides: &[String],
        token: Option<String>,
    ) -> Result<(Vec<Endpoint>, Option<String>)> {
        let read = CapioConfig::resolve(&server.to_string_lossy(), Some(config), overrides)?;
        Ok((read.places()?, token.or(read.control_token())))
    }

    /// Connect to `places` instead of the servers given before: their text.
    fn go_to(targets: &Targets, (places, token): (Vec<Endpoint>, Option<String>)) -> String {
        let text: Vec<String> = places.iter().map(Endpoint::to_string).collect();
        if let Ok(mut known) = targets.lock() {
            let target = |endpoint| Target {
                endpoint,
                token: token.clone(),
            };
            known.given = places.into_iter().map(target).collect();
        }
        text.join(" and ")
    }

    /// Find the servers every `interval`, or less often when that takes long.
    #[allow(clippy::too_many_arguments)] // it is called in one place, to start the thread
    fn finder(
        running: Option<&Option<String>>,
        targets: &Targets,
        headscale: Option<HeadscaleSource>,
        interval: Duration,
        timeout: Duration,
        look: &Receiver<()>,
        found: &Sender<Message>,
        updates: &Sender<Update>,
    ) {
        let mut monitor = Monitor::new(Vec::new(), timeout);
        let mut machines = Vec::new();
        let mut machines_read: Option<Instant> = None;
        loop {
            let instances = discover::instances();
            let missing = running.and_then(|token| Self::look(&instances, token, targets));
            if machines_read.is_none_or(|read| read.elapsed() >= HEADSCALE_EVERY) {
                machines = Self::read_headscale(&headscale, targets, updates);
                machines_read = Some(Instant::now());
            }
            let current = Self::current(targets);
            let nowhere = current.is_empty();
            monitor.set_targets(current);
            let started = Instant::now();
            monitor.route();
            let pause = refresher::pause(started.elapsed(), interval, FIND_AT_MOST);
            let mut unreachable = monitor.errors();
            unreachable.extend(missing.filter(|_| nowhere));
            let message = Message::Found(Found {
                routes: monitor.routes(),
                headscale: machines.clone(),
                unreachable,
                nowhere,
                instances,
            });
            if found.send(message).is_err() {
                return;
            }
            match look.recv_timeout(pause) {
                Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => {}
                Ok(()) => while look.try_recv().is_ok() {}, // one look serves them all
            }
        }
    }

    fn runner(
        targets: &Targets,
        timeout: Duration,
        runs: &Receiver<Run>,
        refresh: &Sender<Message>,
    ) {
        let mut monitor = Monitor::new(Vec::new(), timeout);
        while let Ok(run) = runs.recv() {
            monitor.set_targets(Self::current(targets));
            let result = monitor
                .request(&run.node, run.request, &run.args)
                .map_err(|error| format!("{error:#}"));
            if run.request.changes_state() {
                // show what the request changed
                let _ = refresh.send(Message::Refresh(Some(run.node.clone())));
            }
            let _ = run.answer.send(result); // whoever asked may have left
        }
    }

    fn measurer(
        targets: &Targets,
        timeout: Duration,
        measures: &Receiver<Measure>,
        updates: &Sender<Update>,
    ) {
        let mut monitor = Monitor::new(Vec::new(), timeout);
        let mut waiting: Option<Measure> = None;
        while let Some(measure) = waiting.take().or_else(|| measures.recv().ok()) {
            monitor.set_targets(Self::current(targets));
            let mut link = None;
            for done in 0..=measure.links.len() {
                let next = measure.links.get(done).cloned();
                let update = Update::Measuring {
                    done,
                    total: measure.links.len(),
                    link: link.take(),
                    next: next.clone(),
                    asked: measure.asked,
                };
                if updates.send(update).is_err() {
                    return;
                }
                if !measure.asked {
                    waiting = measures.try_recv().ok();
                    if waiting.is_some() {
                        break;
                    }
                }
                if let Some((from, to)) = next {
                    let (rounds, bytes) = (measure.rounds, measure.bytes);
                    link = Some(Box::new(monitor.measure_link(&from, &to, rounds, bytes)));
                }
            }
        }
    }

    /// Look for the server that runs here. Its restart, or another one in its place, is followed.
    /// Why there is none, if there is none.
    fn look(instances: &[Instance], token: &Option<String>, targets: &Targets) -> Option<String> {
        let mut known = targets.lock().ok()?;
        let current = known.local.as_ref().map(|target| &target.endpoint);
        let (local, missing) = match discover::choose(instances, current) {
            Ok(endpoint) => {
                let token = token.clone();
                (Some(Target { endpoint, token }), None)
            }
            Err(why) => (None, Some(why)),
        };
        known.local = local;
        missing
    }

    fn current(targets: &Targets) -> Vec<Target> {
        targets.lock().map(|known| known.all()).unwrap_or_default()
    }

    /// Read the nodes of Headscale, and add the endpoints of the servers in the tailnet.
    fn read_headscale(
        source: &Option<HeadscaleSource>,
        targets: &Targets,
        updates: &Sender<Update>,
    ) -> Vec<HeadscaleNode> {
        let Some(source) = source else {
            return Vec::new();
        };
        let nodes = match source.api.nodes(&source.tag) {
            Ok(nodes) => nodes,
            Err(error) => {
                let _ = updates.send(Update::Problem(format!("Headscale: {error:#}")));
                return Vec::new();
            }
        };
        if source.port != 0
            && let Ok(mut known) = targets.lock()
        {
            known.tailnet = nodes
                .iter()
                .filter(|node| node.online)
                .filter_map(|node| node.endpoint(source.port))
                .map(|endpoint| Target {
                    endpoint,
                    token: source.token.clone(),
                })
                .collect();
        }
        nodes
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::monitor::tests::FakeServer;

    #[test]
    fn the_server_that_runs_here_is_followed() {
        let at = |path: &str| Instance {
            pid: Some(1),
            socket: Some(path.into()),
        };
        let targets: Targets = Arc::default();
        let look = |instances: &[Instance]| {
            let missing = Poller::look(instances, &Some("t".into()), &targets);
            let paths: Vec<String> = Poller::current(&targets)
                .iter()
                .map(|t| t.endpoint.to_string())
                .collect();
            (paths, missing.is_some())
        };
        assert_eq!(look(&[]), (vec![], true));
        assert_eq!(look(&[at("/a")]), (vec!["unix:/a".into()], false));
        assert_eq!(look(&[at("/b"), at("/a")]), (vec!["unix:/a".into()], false));
        assert_eq!(look(&[at("/b")]), (vec!["unix:/b".into()], false));
        assert_eq!(look(&[]), (vec![], true));
    }

    #[test]
    fn a_configuration_tells_where_to_connect() {
        use std::os::unix::fs::PermissionsExt;
        let server = FakeServer::start("a", &[]);
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("capio_server");
        let write = |enabled: bool| {
            let config = serde_json::json!({"capio.control.enabled": enabled,
                "capio.control.socket": server.path});
            // written aside and moved: a program being written cannot run
            let new = dir.path().join("new");
            std::fs::write(&new, format!("#!/bin/sh\necho '{config}'\n")).unwrap();
            std::fs::set_permissions(&new, std::fs::Permissions::from_mode(0o755)).unwrap();
            std::fs::rename(&new, &program).unwrap();
        };
        let (sender, updates) = mpsc::channel();
        let second = Duration::from_secs(1);
        let watch = Watch::These(Vec::new());
        let poller = Poller::start(watch, None, second * 60, second * 5, sender);
        let next = || updates.recv_timeout(second * 5).unwrap();
        assert!(matches!(next(), Update::Snapshot(s) if s.nowhere));
        let locate = || {
            let (answer, reply) = oneshot::channel();
            poller.send(Command::Locate {
                server: program.clone(),
                config: "/some.yaml".into(),
                answer,
            });
            reply.blocking_recv().unwrap()
        };
        write(false);
        assert!(locate().unwrap_err().contains("control service is off"));
        assert!(matches!(next(), Update::Snapshot(s) if s.nowhere));
        write(true);
        locate().unwrap();
        assert!(matches!(next(), Update::Snapshot(s) if s.servers[0].node == "a"));
    }

    #[test]
    fn the_threads_refresh_run_and_measure() {
        let server = FakeServer::start("a", &["b"]);
        let (sender, updates) = mpsc::channel();
        let poller = Poller::start(
            Watch::These(vec![server.target()]),
            None,
            Duration::from_secs(60),
            Duration::from_secs(5),
            sender,
        );
        let any = || updates.recv_timeout(Duration::from_secs(5)).unwrap();
        // each server is shown when it answers, so snapshots may come in between
        let next = || loop {
            match any() {
                Update::Snapshot(_) => {}
                other => return other,
            }
        };
        assert!(matches!(any(), Update::Snapshot(s) if s.servers.len() == 2));
        let files = |s: &Snapshot| s.servers.iter().all(|s| !s.files.memory.is_empty());
        while !matches!(any(), Update::Snapshot(s) if files(&s)) {}

        let (answer, reply) = oneshot::channel();
        poller.send(Command::Run(Run {
            node: "b".into(),
            request: Request::Release,
            args: "3".into(),
            answer,
        }));
        assert_eq!(reply.blocking_recv().unwrap().unwrap()["released"], 3);
        // a request that changes a server refreshes at once, well before the interval
        assert!(matches!(any(), Update::Snapshot(_)));

        let pair = |from: &str, to: &str| (from.to_string(), to.to_string());
        poller.send(Command::Measure(Measure {
            links: vec![pair("a", "b"), pair("b", "a")],
            rounds: 2,
            bytes: 0,
            asked: true,
        }));
        assert!(matches!(
            next(),
            Update::Measuring {
                done: 0,
                total: 2,
                ..
            }
        ));
        assert!(matches!(next(), Update::Measuring { done: 1, .. }));
        assert!(
            matches!(next(), Update::Measuring { done: 2, link: Some(l), .. } if l.from == "b")
        );
    }
}
