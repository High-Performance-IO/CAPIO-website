//! The threads that ask the servers, so that the interface never waits for them.
//!
//! There are three, each with its own connections: one refreshes, one runs the requests of the
//! user, one measures the links. A slow measure or a server that does not answer therefore holds
//! up neither the refresh nor a release.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};

use crate::config::CapioConfig;
use crate::discover::{self, Instance};
use crate::headscale::{self, HeadscaleNode};
use crate::launch::{self, CONTROL_ON};
use crate::monitor::{Link, Monitor, Snapshot, Target};
use crate::protocol::{Endpoint, Request};

/// Where the poller reads the nodes of Headscale, to reach every server inside the tailnet.
#[derive(Clone, Debug)]
pub struct HeadscaleSource {
    pub url: String,
    pub api_key: String,
    pub tag: String,
    /// The port of the control service in the tailnet: 0 to only list the nodes.
    pub port: u16,
    pub token: Option<String>,
}

/// Who asked for a request, and so who gets its reply.
#[derive(Clone, Debug, PartialEq)]
pub enum Origin {
    /// A line of the console.
    Console,
    /// The window with the configuration of a server.
    Config,
    /// The window with the content of a file.
    Content,
    /// An action on a row: what it does, for people.
    Action(String),
}

/// A request for one server.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub node: String,
    pub request: Request,
    pub args: String,
    pub origin: Origin,
}

/// What the interface asks the poller.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// Refresh now.
    Refresh,
    /// Measure every link between `nodes`: `rounds` pings and a probe of `bytes`.
    Measure {
        nodes: Vec<String>,
        rounds: u32,
        bytes: u64,
    },
    /// Run requests, one after the other.
    Run(Vec<Run>),
    /// Read this configuration with this capio_server, and connect where it says.
    Locate { server: PathBuf, config: PathBuf },
    /// Start this capio_server with this configuration, and connect to it.
    Start { server: PathBuf, config: PathBuf },
}

/// What the poller tells the interface.
#[derive(Clone, Debug)]
pub enum Update {
    Snapshot(Box<Snapshot>),
    /// The measure of the links goes on: how many are done, of how many.
    Measuring {
        done: usize,
        total: usize,
        /// The one that was measured.
        link: Option<Link>,
        /// The one that is being measured.
        next: Option<(String, String)>,
    },
    /// The reply to a request: its JSON, or its error.
    Reply {
        run: Run,
        result: Result<serde_json::Value, String>,
    },
    /// The end of a Locate: where the monitor connects now, or what is wrong.
    Located(Result<String, String>),
    /// The end of a Start: what was started, or why it was not.
    Started(Result<String, String>),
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

/// The nodes to measure the links of, the pings and the bytes for each.
type Measure = (Vec<String>, u32, u64);

/// The threads that ask the servers. They end with the process: none is waited for, because it
/// may be waiting for a server that is down.
pub struct Poller {
    refresh: Sender<()>,
    runs: Sender<Vec<Run>>,
    measures: Sender<Measure>,
    targets: Targets,
    token: Option<String>,
    updates: Sender<Update>,
}

impl Poller {
    /// Refresh every `interval`, and send what the servers answer to `updates`.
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
        let (refresh, refresh_rx) = mpsc::channel();
        let (runs, runs_rx) = mpsc::channel();
        let (measures, measures_rx) = mpsc::channel();
        {
            let (targets, updates) = (targets.clone(), updates.clone());
            thread::spawn(move || {
                Self::refresher(
                    running.as_ref(),
                    &targets,
                    headscale,
                    interval,
                    timeout,
                    &refresh_rx,
                    &updates,
                )
            });
        }
        {
            let (targets, updates, refresh) = (targets.clone(), updates.clone(), refresh.clone());
            thread::spawn(move || Self::runner(&targets, timeout, &runs_rx, &updates, &refresh));
        }
        {
            let (targets, updates) = (targets.clone(), updates.clone());
            thread::spawn(move || Self::measurer(&targets, timeout, &measures_rx, &updates));
        }
        Poller {
            refresh,
            runs,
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
            Command::Refresh => self.refresh.send(()).is_ok(),
            Command::Run(runs) => self.runs.send(runs).is_ok(),
            Command::Measure {
                nodes,
                rounds,
                bytes,
            } => self.measures.send((nodes, rounds, bytes)).is_ok(),
            Command::Locate { server, config } => {
                self.locate(server, config);
                true
            }
            Command::Start { server, config } => {
                self.start_server(server, config);
                true
            }
        };
    }

    /// Read `config` with `server`, in a thread of its own, and connect where it says.
    fn locate(&self, server: PathBuf, config: PathBuf) {
        let (targets, updates) = (self.targets.clone(), self.updates.clone());
        let (token, refresh) = (self.token.clone(), self.refresh.clone());
        thread::spawn(move || {
            let result = Self::read(&server, &config, &[], token)
                .map(|found| Self::go_to(&targets, found))
                .map_err(|error| format!("{}: {error:#}", config.display()));
            let _ = updates.send(Update::Located(result));
            let _ = refresh.send(());
        });
    }

    /// Start `server` with `config`, connect to it, and tell when it stops, in a thread of its own.
    fn start_server(&self, server: PathBuf, config: PathBuf) {
        let (targets, updates) = (self.targets.clone(), self.updates.clone());
        let (token, refresh) = (self.token.clone(), self.refresh.clone());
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
                    let text = format!("started capio_server (pid {pid}), its output is in {log}");
                    (Ok(text), Some(launched))
                }
                Err(error) => (Err(format!("{error:#}")), None),
            };
            let _ = updates.send(Update::Started(result));
            let _ = refresh.send(());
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

    fn refresher(
        running: Option<&Option<String>>,
        targets: &Targets,
        headscale: Option<HeadscaleSource>,
        interval: Duration,
        timeout: Duration,
        refresh: &Receiver<()>,
        updates: &Sender<Update>,
    ) {
        let mut monitor = Monitor::new(Vec::new(), timeout);
        loop {
            let started = Instant::now();
            let missing =
                running.and_then(|token| Self::look(&discover::instances(), token, targets));
            let nodes = Self::read_headscale(&headscale, targets, updates);
            monitor.set_targets(Self::current(targets));
            let mut snapshot = monitor.snapshot();
            snapshot.headscale = nodes;
            snapshot.nowhere = Self::current(targets).is_empty();
            if snapshot.nowhere {
                snapshot.unreachable.extend(missing);
            }
            if updates.send(Update::Snapshot(Box::new(snapshot))).is_err() {
                return;
            }
            let wait = interval.saturating_sub(started.elapsed());
            match refresh.recv_timeout(wait.max(Duration::from_millis(50))) {
                Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => {}
                Ok(()) => while refresh.try_recv().is_ok() {}, // one refresh serves them all
            }
        }
    }

    fn runner(
        targets: &Targets,
        timeout: Duration,
        runs: &Receiver<Vec<Run>>,
        updates: &Sender<Update>,
        refresh: &Sender<()>,
    ) {
        let mut monitor = Monitor::new(Vec::new(), timeout);
        while let Ok(batch) = runs.recv() {
            monitor.set_targets(Self::current(targets));
            let only_reads = batch.iter().all(|run| run.origin == Origin::Content);
            for run in batch {
                let result = monitor
                    .request(&run.node, run.request, &run.args)
                    .map_err(|error| format!("{error:#}"));
                if updates.send(Update::Reply { run, result }).is_err() {
                    return;
                }
            }
            if !only_reads {
                let _ = refresh.send(()); // show what the requests changed
            }
        }
    }

    fn measurer(
        targets: &Targets,
        timeout: Duration,
        measures: &Receiver<Measure>,
        updates: &Sender<Update>,
    ) {
        let mut monitor = Monitor::new(Vec::new(), timeout);
        while let Ok((nodes, rounds, bytes)) = measures.recv() {
            monitor.set_targets(Self::current(targets));
            let pairs: Vec<(String, String)> = nodes
                .iter()
                .flat_map(|from| nodes.iter().map(move |to| (from.clone(), to.clone())))
                .filter(|(from, to)| from != to)
                .collect();
            let mut link = None;
            for done in 0..=pairs.len() {
                let next = pairs.get(done).cloned();
                let update = Update::Measuring {
                    done,
                    total: pairs.len(),
                    link: link.take(),
                    next: next.clone(),
                };
                if updates.send(update).is_err() {
                    return;
                }
                if let Some((from, to)) = next {
                    link = Some(monitor.measure_link(&from, &to, rounds, bytes));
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
        let nodes = match headscale::list_nodes(&source.url, &source.api_key, &source.tag) {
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
        let locate = Command::Locate {
            server: program.clone(),
            config: "/some.yaml".into(),
        };
        write(false);
        poller.send(locate.clone());
        assert!(matches!(next(), Update::Located(Err(e)) if e.contains("control service is off")));
        assert!(matches!(next(), Update::Snapshot(s) if s.nowhere));
        write(true);
        poller.send(locate);
        assert!(matches!(next(), Update::Located(Ok(_))));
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
        let next = || updates.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(matches!(next(), Update::Snapshot(s) if s.servers.len() == 2));

        poller.send(Command::Run(vec![Run {
            node: "b".into(),
            request: Request::Release,
            args: "3".into(),
            origin: Origin::Console,
        }]));
        assert!(matches!(next(), Update::Reply { result: Ok(_), run } if run.node == "b"));
        // a request refreshes at once, well before the interval
        assert!(matches!(next(), Update::Snapshot(_)));

        poller.send(Command::Measure {
            nodes: vec!["a".into(), "b".into()],
            rounds: 2,
            bytes: 0,
        });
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
