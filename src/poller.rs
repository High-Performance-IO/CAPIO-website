//! The threads that ask the servers, so that the interface never waits for them.
//!
//! There are three, each with its own connections: one refreshes, one runs the requests of the
//! user, one measures the links. A slow measure or a server that does not answer therefore holds
//! up neither the refresh nor a release.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::discover::{self, Instance};
use crate::headscale::{self, HeadscaleNode};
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
    /// Measure every link: `rounds` pings and a probe of `bytes`.
    Measure { rounds: u32, bytes: u64 },
    /// Run requests, one after the other.
    Run(Vec<Run>),
}

/// What the poller tells the interface.
#[derive(Clone, Debug)]
pub enum Update {
    Snapshot(Box<Snapshot>),
    /// The measure of the links goes on: how many are done, of how many.
    Measuring {
        done: usize,
        total: usize,
        link: Option<Link>,
    },
    /// The reply to a request: its JSON, or its error.
    Reply {
        run: Run,
        result: Result<serde_json::Value, String>,
    },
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

/// The targets, which change when a server starts here or Headscale lists new ones.
type Targets = Arc<Mutex<Vec<Target>>>;

/// The threads that ask the servers. They end with the process: none is waited for, because it
/// may be waiting for a server that is down.
pub struct Poller {
    refresh: Sender<()>,
    runs: Sender<Vec<Run>>,
    measures: Sender<(u32, u64)>,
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
        let (targets, running) = match watch {
            Watch::These(targets) => (targets, None),
            Watch::Running(token) => (Vec::new(), Some(token)),
        };
        let targets: Targets = Arc::new(Mutex::new(targets));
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
        thread::spawn(move || Self::measurer(&targets, timeout, &measures_rx, &updates));
        Poller {
            refresh,
            runs,
            measures,
        }
    }

    /// Give `command` to the thread that runs it.
    pub fn send(&self, command: Command) {
        // a thread that ended has nobody to answer to
        let _ = match command {
            Command::Refresh => self.refresh.send(()).is_ok(),
            Command::Run(runs) => self.runs.send(runs).is_ok(),
            Command::Measure { rounds, bytes } => self.measures.send((rounds, bytes)).is_ok(),
        };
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
        let mut local = None;
        loop {
            let started = Instant::now();
            let missing = running
                .and_then(|token| Self::look(&discover::instances(), &mut local, token, targets));
            let nodes = Self::read_headscale(&headscale, targets, updates);
            monitor.set_targets(Self::current(targets));
            let mut snapshot = monitor.snapshot();
            snapshot.headscale = nodes;
            snapshot.unreachable.extend(missing);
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
            for run in batch {
                let result = monitor
                    .request(&run.node, run.request, &run.args)
                    .map_err(|error| format!("{error:#}"));
                if updates.send(Update::Reply { run, result }).is_err() {
                    return;
                }
            }
            let _ = refresh.send(()); // show what the requests changed
        }
    }

    fn measurer(
        targets: &Targets,
        timeout: Duration,
        measures: &Receiver<(u32, u64)>,
        updates: &Sender<Update>,
    ) {
        let mut monitor = Monitor::new(Vec::new(), timeout);
        while let Ok((rounds, bytes)) = measures.recv() {
            monitor.set_targets(Self::current(targets));
            monitor.route();
            let nodes = monitor.nodes();
            let pairs: Vec<(&String, &String)> = nodes
                .iter()
                .flat_map(|from| nodes.iter().map(move |to| (from, to)))
                .filter(|(from, to)| from != to)
                .collect();
            let total = pairs.len();
            let start = Update::Measuring {
                done: 0,
                total,
                link: None,
            };
            if updates.send(start).is_err() {
                return;
            }
            for (index, (from, to)) in pairs.into_iter().enumerate() {
                let link = monitor.measure_link(from, to, rounds, bytes);
                let update = Update::Measuring {
                    done: index + 1,
                    total,
                    link: Some(link),
                };
                if updates.send(update).is_err() {
                    return;
                }
            }
        }
    }

    /// Look for the server that runs here: `local` is where it was. Its restart, or another one in
    /// its place, is followed. Why there is none, if there is none.
    fn look(
        instances: &[Instance],
        local: &mut Option<Endpoint>,
        token: &Option<String>,
        targets: &Targets,
    ) -> Option<String> {
        let found = discover::choose(instances, local.as_ref());
        let (found, missing) = match found {
            Ok(endpoint) => (Some(endpoint), None),
            Err(why) => (None, Some(why)),
        };
        if *local != found
            && let Ok(mut targets) = targets.lock()
        {
            targets.retain(|target| Some(&target.endpoint) != local.as_ref());
            targets.extend(found.clone().map(|endpoint| Target {
                endpoint,
                token: token.clone(),
            }));
            *local = found;
        }
        missing
    }

    fn current(targets: &Targets) -> Vec<Target> {
        targets.lock().map(|t| t.clone()).unwrap_or_default()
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
            && let Ok(mut targets) = targets.lock()
        {
            for endpoint in nodes
                .iter()
                .filter(|node| node.online)
                .filter_map(|node| node.endpoint(source.port))
            {
                if !targets.iter().any(|t| t.endpoint == endpoint) {
                    targets.push(Target {
                        endpoint,
                        token: source.token.clone(),
                    });
                }
            }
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
        let mut local = None;
        let mut look = |instances: &[Instance]| {
            let missing = Poller::look(instances, &mut local, &Some("t".into()), &targets);
            let paths = targets.lock().unwrap().clone();
            let paths: Vec<String> = paths.iter().map(|t| t.endpoint.to_string()).collect();
            (paths, missing.is_some())
        };
        assert_eq!(look(&[]), (vec![], true));
        assert_eq!(look(&[at("/a")]), (vec!["unix:/a".into()], false));
        assert_eq!(look(&[at("/b"), at("/a")]), (vec!["unix:/a".into()], false));
        assert_eq!(look(&[at("/b")]), (vec!["unix:/b".into()], false));
        assert_eq!(look(&[]), (vec![], true));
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
