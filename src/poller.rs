//! The threads that ask the servers, so that the page never waits for them.
//!
//! Each has its own connections: some refresh (`refresher.rs`), one runs the requests that change a
//! server, one runs those that only read, one measures the links. A slow measure or a server that
//! does not answer therefore holds up neither the refresh nor a release.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::Result;
use serde_json::Value;
use tokio::sync::oneshot;

use crate::config::{CapioConfig, Place};
use crate::headscale::{Headscale, HeadscaleNode};
use crate::monitor::{Link, Monitor, Snapshot, Target};
use crate::protocol::{Endpoint, Request};
use crate::refresher::{self, Found, Message, Refresher};
use crate::tailnet::{self, Progress};

/// Where the poller reads the nodes of Headscale, to show them.
#[derive(Clone, Debug)]
pub struct HeadscaleSource {
    pub api: Headscale,
    pub tag: String,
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
    /// Connect to the servers of this configuration. The answer is where they are.
    Locate {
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
    /// Something went wrong outside a request.
    Problem(String),
}

/// Which servers the poller connects to: none until the page tells where they are, if it is empty.
#[derive(Clone, Debug, Default)]
pub struct Watch {
    /// The ones at these endpoints.
    pub given: Vec<Target>,
    /// The ones in this tailnet.
    pub tailnet: Option<tailnet::Settings>,
}

impl Watch {
    /// The servers at `endpoints`, with `token`.
    pub fn these(endpoints: Vec<Endpoint>, token: Option<String>) -> Watch {
        let target = |endpoint| Target {
            endpoint,
            token: token.clone(),
        };
        Watch {
            given: endpoints.into_iter().map(target).collect(),
            tailnet: None,
        }
    }
}

impl From<Place> for Watch {
    fn from(place: Place) -> Watch {
        match place {
            Place::Tailnet(settings) => Watch {
                given: Vec::new(),
                tailnet: Some(settings),
            },
            Place::Address(endpoint, token) => Watch::these(vec![endpoint], token),
        }
    }
}

/// The servers in the tailnet that this process joined.
pub fn in_tailnet(settings: &tailnet::Settings) -> Result<Vec<Target>> {
    let target = |name| Target {
        endpoint: Endpoint::Tailnet(name, settings.port),
        token: settings.token.clone(),
    };
    let names = tailnet::servers(&settings.tag)?;
    Ok(names.into_iter().map(target).collect())
}

/// What to connect to, and the machines of the tailnet that were found.
#[derive(Debug, Default)]
struct Known {
    watch: Watch,
    found: Vec<Target>,
}

impl Known {
    fn all(&self) -> Vec<Target> {
        self.watch
            .given
            .iter()
            .chain(&self.found)
            .cloned()
            .collect()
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
        let targets: Targets = Arc::new(Mutex::new(Known {
            watch,
            found: Vec::new(),
        }));
        let (refresh, messages) = mpsc::channel();
        let (look, look_rx) = mpsc::channel();
        let (changes, changes_rx) = mpsc::channel();
        let (reads, reads_rx) = mpsc::channel();
        let (measures, measures_rx) = mpsc::channel();
        {
            let (targets, found, updates) = (targets.clone(), refresh.clone(), updates.clone());
            let joined = look.clone();
            thread::spawn(move || {
                Self::finder(
                    &targets,
                    headscale,
                    interval,
                    timeout,
                    (&joined, &look_rx),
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
            let targets = targets.clone();
            thread::spawn(move || Self::measurer(&targets, timeout, &measures_rx, &updates));
        }
        Poller {
            refresh,
            look,
            changes,
            reads,
            measures,
            targets,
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
            Command::Locate { config, answer } => {
                let located = CapioConfig::resolve(Some(&config), &[])
                    .and_then(|config| config.place())
                    .map_err(|error| format!("{}: {error:#}", config.display()));
                let text = located.map(|place| {
                    let text = place.to_string();
                    if let Ok(mut known) = self.targets.lock() {
                        *known = Known {
                            watch: place.into(),
                            found: Vec::new(),
                        };
                    }
                    text
                });
                let _ = answer.send(text); // whoever asked may have left
                self.look.send(()).is_ok()
            }
        };
    }

    /// Find the servers every `interval`, or less often when that takes long.
    #[allow(clippy::too_many_arguments)] // it is called in one place, to start the thread
    fn finder(
        targets: &Targets,
        headscale: Option<HeadscaleSource>,
        interval: Duration,
        timeout: Duration,
        (joined, look): (&Sender<()>, &Receiver<()>),
        found: &Sender<Message>,
        updates: &Sender<Update>,
    ) {
        let mut monitor = Monitor::new(Vec::new(), timeout);
        let mut machines = Vec::new();
        let mut machines_read: Option<Instant> = None;
        loop {
            let (progress, problem) = Self::look(targets, joined);
            if machines_read.is_none_or(|read| read.elapsed() >= HEADSCALE_EVERY) {
                machines = Self::read_headscale(&headscale, updates);
                machines_read = Some(Instant::now());
            }
            let current = Self::current(targets);
            let nowhere = current.is_empty();
            monitor.set_targets(current);
            let started = Instant::now();
            monitor.route();
            let pause = refresher::pause(started.elapsed(), interval, FIND_AT_MOST);
            let mut unreachable = monitor.errors();
            unreachable.extend(problem);
            let message = Message::Found(Found {
                routes: monitor.routes(),
                headscale: machines.clone(),
                unreachable,
                nowhere,
                tailnet: progress,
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

    /// Join the tailnet, if the servers are in one, and look for them there: how far the node is, and
    /// what went wrong. `joined` is told when it has joined.
    fn look(targets: &Targets, joined: &Sender<()>) -> (Option<Progress>, Option<String>) {
        let wanted = || Some(targets.lock().ok()?.watch.tailnet.clone()).flatten();
        let Some(settings) = wanted() else {
            return (None, None);
        };
        let joined = joined.clone();
        let progress = tailnet::keep_joined(&settings, move || {
            let _ = joined.send(());
        });
        let found = match &progress {
            Progress::Joined { .. } => in_tailnet(&settings),
            _ => Ok(Vec::new()),
        };
        let (found, problem) = match found {
            Ok(found) => (Some(found), None),
            Err(error) => (None, Some(format!("the tailnet: {error:#}"))),
        };
        // another configuration may have been chosen meanwhile, and a failure loses no server
        if wanted().as_ref() == Some(&settings)
            && let Some(found) = found
            && let Ok(mut known) = targets.lock()
        {
            known.found = found;
        }
        (Some(progress), problem)
    }

    fn current(targets: &Targets) -> Vec<Target> {
        targets.lock().map(|known| known.all()).unwrap_or_default()
    }

    /// Read the nodes of Headscale.
    fn read_headscale(
        source: &Option<HeadscaleSource>,
        updates: &Sender<Update>,
    ) -> Vec<HeadscaleNode> {
        let Some(source) = source else {
            return Vec::new();
        };
        match source.api.nodes(&source.tag) {
            Ok(nodes) => nodes,
            Err(error) => {
                let _ = updates.send(Update::Problem(format!("Headscale: {error:#}")));
                Vec::new()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::monitor::tests::FakeServer;

    #[test]
    fn a_configuration_tells_where_to_connect() {
        let server = FakeServer::start("a", &[]);
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("capio.yaml");
        let (sender, updates) = mpsc::channel();
        let second = Duration::from_secs(1);
        let poller = Poller::start(Watch::default(), None, second * 60, second * 5, sender);
        let next = || updates.recv_timeout(second * 5).unwrap();
        assert!(matches!(next(), Update::Snapshot(s) if s.nowhere));
        let locate = |enabled: bool| {
            let port = server.endpoint.to_string().replace("mtcl:127.0.0.1:", "");
            let text = format!(
                "capio: {{control: {{enabled: {enabled}, token: t}}, backend: {{selected: mtcl, \
                 config: [mtcl: {{port: {port}}}]}}}}"
            );
            std::fs::write(&file, text).unwrap();
            let (answer, reply) = oneshot::channel();
            let config = file.clone();
            poller.send(Command::Locate { config, answer });
            reply.blocking_recv().unwrap()
        };
        assert!(
            locate(false)
                .unwrap_err()
                .contains("control service is off")
        );
        assert!(matches!(next(), Update::Snapshot(s) if s.nowhere));
        assert_eq!(locate(true).unwrap(), server.endpoint.to_string());
        assert!(matches!(next(), Update::Snapshot(s) if s.servers[0].node == "a"));
        assert_eq!(server.requests.lock().unwrap()[0], "0 . t"); // the token, first
    }

    #[test]
    fn the_threads_refresh_run_and_measure() {
        let server = FakeServer::start("a", &["b"]);
        let (sender, updates) = mpsc::channel();
        let poller = Poller::start(
            Watch::these(vec![server.endpoint.clone()], None),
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
