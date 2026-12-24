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

use anyhow::{Context, Result, bail};
use serde_json::Value;
use tokio::sync::oneshot;

use crate::announcements::{Announced, Listener};
use crate::config::{CapioConfig, Place};
use crate::discover;
use crate::headscale::{Headscale, HeadscaleNode};
use crate::monitor::{Link, MONITOR, Monitor, Snapshot, Target};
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

/// Which servers the poller connects to.
#[derive(Clone, Debug)]
pub enum Watch {
    /// The ones of this machine, as their own settings say, with this token if there is one. Without
    /// a server here, the ones that the variables of the monitor tell of.
    Here(Option<String>),
    /// The ones at these endpoints.
    These(Vec<Target>),
    /// The ones that are found there.
    In(Place),
}

impl Watch {
    /// The servers at `endpoints`, with `token`.
    pub fn these(endpoints: Vec<Endpoint>, token: Option<String>) -> Watch {
        let target = |endpoint| Target {
            endpoint,
            token: token.clone(),
            found: false,
        };
        Watch::These(endpoints.into_iter().map(target).collect())
    }
}

/// Where the servers are if none runs on this machine: where the variables of the monitor say, or
/// else where MTCL servers announce themselves by default, if there is a token for them.
fn elsewhere(token: Option<&str>) -> Result<Place> {
    let mut overrides = vec!["capio.control.enabled=true".to_string()];
    overrides.extend(token.map(|token| format!("capio.control.token={token}")));
    let mut config = CapioConfig::resolve(None, &overrides)?;
    if !config.has_backend() {
        if config.control_token().is_none() {
            bail!("give the configuration of the servers with -c, or their token");
        }
        overrides.push("capio.backend.selected=mtcl".into());
        config = CapioConfig::resolve(None, &overrides)?;
    }
    config.place()
}

/// Looks for the servers, and keeps what that takes.
#[derive(Default)]
pub struct Search {
    /// The servers of this machine, and where they are.
    pids: Vec<u32>,
    here: Option<Place>,
    listener: Option<Listener>,
}

impl Search {
    /// Where the servers of `watch` are, if they are to be found.
    pub fn place(&mut self, watch: &Watch) -> Result<Option<Place>> {
        let token = match watch {
            Watch::These(_) => return Ok(None),
            Watch::In(place) => return Ok(Some(place.clone())),
            Watch::Here(token) => token.as_deref(),
        };
        let pids = discover::servers();
        // the place stays when the servers end: they may start again
        if !pids.is_empty() && (pids != self.pids || self.here.is_none()) {
            self.here = Some(discover::place(&pids, token)?);
        }
        self.pids = pids;
        if self.here.is_none() {
            // CAPIO servers run on Linux only: elsewhere none is ever here
            let none = if cfg!(target_os = "linux") {
                "no capio_server runs on this machine"
            } else {
                "CAPIO servers run on Linux"
            };
            self.here = Some(elsewhere(token).context(none)?);
            // a server that starts here later is looked for again
            return Ok(self.here.take());
        }
        Ok(self.here.clone())
    }

    /// The servers in `place`; the tailnet has to be joined before.
    pub fn servers(&mut self, place: &Place) -> Result<Vec<Target>> {
        let (endpoints, token) = match place {
            Place::Tailnet(settings) => {
                let names = tailnet::servers(&settings.tag)?;
                let at = |name| Endpoint::Tailnet(name, settings.port);
                (names.into_iter().map(at).collect(), &settings.token)
            }
            Place::Mtcl(settings) => {
                if self
                    .listener
                    .as_ref()
                    .is_none_or(|l| l.settings != *settings)
                {
                    self.listener = None;
                    self.listener = Some(Listener::start(settings)?);
                    if matches!(settings.announced, Announced::Group(_)) {
                        thread::sleep(HEARD);
                    }
                }
                let listener = self.listener.as_ref();
                let found = listener.map_or(Ok(Vec::new()), Listener::servers)?;
                (found, &settings.token)
            }
        };
        let target = |endpoint| Target {
            endpoint,
            token: token.clone(),
            found: true,
        };
        Ok(endpoints.into_iter().map(target).collect())
    }
}

/// What to connect to, and the servers that were found.
#[derive(Debug)]
struct Known {
    watch: Watch,
    /// How many times `watch` changed.
    turn: usize,
    found: Vec<Target>,
}

impl Known {
    fn all(&self) -> Vec<Target> {
        match &self.watch {
            Watch::These(given) => given.clone(),
            _ => self.found.clone(),
        }
    }
}

type Targets = Arc<Mutex<Known>>;

/// How long the servers are listened to before the first look: each one announces itself once a second.
const HEARD: Duration = Duration::from_millis(2200);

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
            turn: 0,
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
                    .and_then(|read| Ok(read.place()?.beside(&config)))
                    .map_err(|error| format!("{}: {error:#}", config.display()));
                let text = located.map(|place| {
                    let text = place.to_string();
                    if let Ok(mut known) = self.targets.lock() {
                        *known = Known {
                            watch: Watch::In(place),
                            turn: known.turn + 1,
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
        let mut search = Search::default();
        let mut machines = Vec::new();
        let mut machines_read: Option<Instant> = None;
        loop {
            let (progress, problem) = Self::look(targets, &mut search, joined);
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
                    let measured = if from == MONITOR {
                        monitor.measure_monitor(&to, rounds)
                    } else {
                        monitor.measure_link(&from, &to, rounds, bytes)
                    };
                    link = Some(Box::new(measured));
                }
            }
        }
    }

    /// Look for the servers, and join their tailnet if they are in one: how far the node is, and what
    /// went wrong. `joined` is told when it has joined.
    fn look(
        targets: &Targets,
        search: &mut Search,
        joined: &Sender<()>,
    ) -> (Option<Progress>, Option<String>) {
        let Ok((watch, turn)) = targets.lock().map(|k| (k.watch.clone(), k.turn)) else {
            return (None, None);
        };
        let place = match search.place(&watch) {
            Ok(Some(place)) => place,
            Ok(None) => return (None, None),
            Err(error) => return (None, Some(format!("{error:#}"))),
        };
        let mut progress = None;
        if let Place::Tailnet(settings) = &place {
            let joined = joined.clone();
            let state = tailnet::keep_joined(settings, move || {
                let _ = joined.send(());
            });
            let ready = matches!(state, Progress::Joined { .. });
            progress = Some(state);
            if !ready {
                return (progress, None);
            }
        }
        let problem = match search.servers(&place) {
            // a failure loses no server
            Err(error) => Some(format!("{place}: {error:#}")),
            Ok(found) => {
                if let Ok(mut known) = targets.lock()
                    && known.turn == turn
                // the user may have chosen others meanwhile
                {
                    known.found = found;
                }
                None
            }
        };
        (progress, problem)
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
        let tokens = dir.path().join("tokens"); // where the server announces itself
        std::fs::create_dir(&tokens).unwrap();
        let address = server.endpoint.to_string().replace("mtcl:", "TCP:");
        std::fs::write(tokens.join("a.capio"), address).unwrap();
        let (sender, updates) = mpsc::channel();
        let second = Duration::from_secs(1);
        let poller = Poller::start(
            Watch::these(Vec::new(), None),
            None,
            second * 60,
            second * 5,
            sender,
        );
        let next = || updates.recv_timeout(second * 5).unwrap();
        assert!(matches!(next(), Update::Snapshot(s) if s.nowhere));
        let locate = |enabled: bool| {
            let text = format!(
                "capio: {{control: {{enabled: {enabled}, token: t}}, backend: {{selected: mtcl}}, \
                 discovery: {{selected: fs, config: [fs: {{token_directory: tokens}}]}}}}"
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
        assert!(locate(true).unwrap().ends_with("tokens"));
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
