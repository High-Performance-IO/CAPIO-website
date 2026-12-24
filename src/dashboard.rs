//! What the window shows: the state of the servers, in sections, and the actions on them. The window
//! calls these functions from threads of its own: each one may wait for a server.

use std::collections::BTreeMap;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde_json::{Value, json};
use tokio::sync::oneshot;

use crate::content::{self, Block};
use crate::headscale::{Change, Headscale};
use crate::paths;
use crate::poller::{Command, Poller, Run, Update};
use crate::protocol::Request;
use crate::state::{EventKind, State};
use crate::view;

/// What does not change while the dashboard runs.
#[derive(Clone, Debug)]
pub struct Facts {
    /// Seconds between two refreshes.
    pub interval: f64,
    /// The tailnet to show, with `--headscale`.
    pub tailnet: Option<Tailnet>,
}

/// The tailnet that the dashboard shows.
#[derive(Clone, Debug)]
pub struct Tailnet {
    pub api: Headscale,
    /// The tag of the CAPIO servers there; empty if they have none.
    pub tag: String,
    /// Whether the window may change it.
    pub manages: bool,
}

/// The sections as they were last written, each with the revision when it changed.
#[derive(Default)]
struct Board {
    revision: u64,
    sections: BTreeMap<&'static str, (u64, Arc<Value>)>,
}

/// What changed after a revision.
pub struct Changes {
    pub revision: u64,
    /// The time of the dashboard, which the ages are counted from.
    pub now_ms: i64,
    pub sections: Vec<(&'static str, Arc<Value>)>,
}

/// Something to call when the sections change: the window draws itself again.
type Wake = Box<dyn Fn() + Send>;

/// The dashboard: what it knows, and who asks the servers.
pub struct Dashboard {
    facts: Facts,
    poller: Poller,
    state: Mutex<State>,
    board: Mutex<Board>,
    wake: Mutex<Option<Wake>>,
}

/// Lock `mutex`. A thread that panicked while it held the lock does not take the dashboard down.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What came of an action, for people.
#[derive(Clone, Debug, serde::Serialize)]
pub struct Outcome {
    pub ok: bool,
    pub text: String,
}

impl Dashboard {
    /// A dashboard that applies `updates`, those of `poller`, in a thread of its own.
    pub fn start(
        facts: Facts,
        poller: Poller,
        state: State,
        updates: Receiver<Update>,
    ) -> Arc<Dashboard> {
        let dashboard = Arc::new(Dashboard {
            facts,
            poller,
            state: Mutex::new(state),
            board: Mutex::default(),
            wake: Mutex::new(None),
        });
        dashboard.publish(true);
        let this = dashboard.clone();
        std::thread::spawn(move || {
            while let Ok(update) = updates.recv() {
                let heavy = matches!(update, Update::Snapshot(_));
                let command = lock(&this.state).update(update);
                if let Some(command) = command {
                    this.poller.send(command);
                }
                this.publish(heavy);
            }
        });
        dashboard
    }

    pub fn facts(&self) -> &Facts {
        &self.facts
    }

    /// Call `wake` whenever a section changes.
    pub fn on_change(&self, wake: impl Fn() + Send + 'static) {
        *lock(&self.wake) = Some(Box::new(wake));
    }

    /// Write the sections that may have changed, all of them if `heavy`, and tell the window.
    fn publish(&self, heavy: bool) {
        let mut board = lock(&self.board);
        let next = board.revision + 1;
        let mut changed = false;
        {
            let state = lock(&self.state);
            let names = view::LIGHT.iter();
            for name in names.chain(view::HEAVY.iter().filter(|_| heavy)) {
                let section = view::section(&state, name);
                if board
                    .sections
                    .get(name)
                    .is_none_or(|(_, old)| **old != section)
                {
                    board.sections.insert(name, (next, Arc::new(section)));
                    changed = true;
                }
            }
        }
        if changed {
            board.revision = next;
            drop(board);
            if let Some(wake) = lock(&self.wake).as_ref() {
                wake();
            }
        }
    }

    /// The sections that changed after the revision `since`; all of them after 0.
    pub fn changes(&self, since: u64) -> Changes {
        let board = lock(&self.board);
        let sections = board.sections.iter();
        let changed = sections.filter(|(_, (revision, _))| *revision > since);
        Changes {
            revision: board.revision,
            now_ms: crate::format::now_ms(),
            sections: changed
                .map(|(name, (_, section))| (*name, section.clone()))
                .collect(),
        }
    }

    fn note(&self, kind: EventKind, node: &str, text: impl Into<String>) {
        lock(&self.state).note(kind, node, text);
        self.publish(false);
    }

    /// Run a request on the server `node`: its reply, or what went wrong.
    fn ask(&self, node: &str, request: Request, args: String) -> Result<Value, String> {
        let (answer, reply) = oneshot::channel();
        self.poller.send(Command::Run(Run {
            node: node.to_string(),
            request,
            args,
            answer,
        }));
        reply
            .blocking_recv()
            .unwrap_or_else(|_| Err("the monitor is ending".into()))
    }

    /// Run a request that changes a server, and write what came of it among the events.
    fn act(&self, node: &str, request: Request, args: String, what: String) -> Outcome {
        let result = self.ask(node, request, args);
        let (kind, text) = match &result {
            Ok(_) => (EventKind::Action, what),
            Err(error) => (EventKind::Problem, format!("{what} failed: {error}")),
        };
        self.note(kind, node, text.clone());
        Outcome {
            ok: result.is_ok(),
            text,
        }
    }

    // ---- what the dashboard knows

    /// A page of the files.
    pub fn files(&self, query: &crate::files::Query) -> Value {
        crate::files::page(&lock(&self.state), query)
    }

    /// One file, or null.
    pub fn file(&self, node: &str, path: &str, memory: Option<bool>) -> Value {
        crate::files::one(&lock(&self.state), node, path, memory)
    }

    /// The speeds of every connection since it started.
    pub fn traffic(&self) -> Value {
        view::traffic(&lock(&self.state))
    }

    // ---- the requests to the servers

    /// Release blocked apps, given by their server and the id of their wait: the server answers
    /// them now.
    pub fn release(&self, waits: &[(String, u64)]) -> Vec<Outcome> {
        let mut outcomes = Vec::new();
        for (node, id) in waits {
            let what = {
                let state = lock(&self.state);
                let mut waiters = state.waiters();
                let waiter = waiters.find(|(on, waiter)| on == node && waiter.id == *id);
                waiter.map(|(_, waiter)| {
                    let path = waiter.path().unwrap_or("its wait");
                    let who = crate::causes::who(waiter);
                    let request = waiter.request();
                    (
                        waiter.releasable,
                        format!("Released {who} from {request} of {path}"),
                    )
                })
            };
            outcomes.push(match what {
                Some((true, what)) => self.act(node, Request::Release, id.to_string(), what),
                Some((false, _)) => Outcome {
                    ok: false,
                    text: "This wait cannot be released: commit its file instead.".into(),
                },
                None => Outcome {
                    ok: false,
                    text: "The app does not wait any more.".into(),
                },
            });
        }
        outcomes
    }

    /// Commit files, each on a server that holds it: a commit anywhere else wakes nobody.
    pub fn commit(&self, files: &[(String, String)]) -> Vec<Outcome> {
        let mut outcomes = Vec::new();
        for (node, path) in files {
            let held = lock(&self.state)
                .snapshot
                .server(node)
                .is_some_and(|server| {
                    let open = |p: &String, committed: bool| p == path && !committed;
                    server
                        .files
                        .memory
                        .iter()
                        .any(|f| open(&f.path, f.committed))
                        || server.files.fs.iter().any(|f| open(&f.path, f.committed))
                });
            outcomes.push(if held {
                let what = format!("Committed {path}");
                self.act(node, Request::Commit, path.clone(), what)
            } else {
                Outcome {
                    ok: false,
                    text: format!("{node} holds no {path} that is still to be committed."),
                }
            });
        }
        outcomes
    }

    /// Measure links, given as pairs of servers; all of them if there are none.
    pub fn measure(&self, links: Vec<(String, String)>) -> Result<(), String> {
        let command = lock(&self.state).measure(links)?;
        self.poller.send(command);
        self.publish(false);
        Ok(())
    }

    /// Any request, as the console sends them. One that changes the server must be `confirmed`.
    pub fn request(
        &self,
        node: &str,
        request: &str,
        args: &str,
        confirmed: bool,
    ) -> Result<Value, String> {
        let request =
            Request::parse(request).ok_or_else(|| format!("There is no request {request}."))?;
        let args = args.trim().to_string();
        if !request.changes_state() {
            let reply = self.ask(node, request, args)?;
            return Ok(hide_if_config(request, reply));
        }
        if !confirmed {
            return Err(format!(
                "{} changes the server: confirm it first.",
                request.name()
            ));
        }
        let what = format!("{} {args}", request.name());
        let outcome = self.act(node, request, args, what);
        if outcome.ok {
            Ok(json!({"done": outcome.text}))
        } else {
            Err(outcome.text)
        }
    }

    /// The configuration that `node` runs with, without its secrets.
    pub fn config(&self, node: &str) -> Result<Value, String> {
        let reply = self.ask(node, Request::Config, String::new())?;
        Ok(hide_if_config(Request::Config, reply))
    }

    /// The block of `path` on `node` that `offset` is in. The server gives what it has: this blocks
    /// no app.
    pub fn content(&self, node: &str, path: &str, offset: u64) -> Result<Block, String> {
        let (start, args) = content::request(offset, path);
        let reply = self.ask(node, Request::Read, args).map_err(|error| {
            if error.contains("invalid request code") {
                format!(
                    "{node} runs a CAPIO that cannot show files yet: update it and start it again."
                )
            } else {
                error
            }
        })?;
        content::block(start, reply).map_err(|error| format!("{error:#}"))
    }

    // ---- where the servers are

    /// Connect to the servers of the configuration at the path `typed`.
    pub fn connect(&self, typed: &str) -> Result<String, String> {
        let config = paths::check(typed)?;
        let (answer, reply) = oneshot::channel();
        self.poller.send(Command::Locate { config, answer });
        let place = reply.blocking_recv().map_err(|error| error.to_string())??;
        Ok(format!("Connecting to the servers in {place}"))
    }

    // ---- the tailnet

    fn tailnet_api(&self) -> Result<&Tailnet, String> {
        let text = "No tailnet is shown: start capio-tools with --headscale.";
        self.facts.tailnet.as_ref().ok_or_else(|| text.into())
    }

    /// The machines, the join keys and the users of the tailnet.
    pub fn tailnet(&self) -> Result<Value, String> {
        let api = &self.tailnet_api()?.api;
        api.overview().map_err(|error| format!("{error:#}"))
    }

    /// Change the tailnet; `machine` names the machine that changes, for the events. What was done,
    /// and the new join key if the change made one: it is nowhere else.
    pub fn change_tailnet(
        &self,
        machine: &str,
        change: &Change,
    ) -> Result<(String, Option<String>), String> {
        let tailnet = self.tailnet_api()?;
        if !tailnet.manages {
            return Err(
                "The tailnet is read-only: start capio-tools with --headscale-manage.".into(),
            );
        }
        let done = change.done(machine);
        let result = tailnet
            .api
            .apply(change)
            .map_err(|error| format!("{error:#}"));
        match &result {
            Ok(_) => self.note(EventKind::Action, "", done.clone()),
            Err(error) => self.note(
                EventKind::Problem,
                "",
                format!("Change of the tailnet failed: {error}"),
            ),
        }
        self.poller.send(Command::Refresh);
        Ok((done, result?))
    }
}

/// The configuration without its secrets. The server hides them already; the window must not show
/// one even if a server does not.
fn hide_if_config(request: Request, mut reply: Value) -> Value {
    if request == Request::Config
        && let Some(values) = reply.as_object_mut()
    {
        for (key, value) in values {
            let name = key.rsplit('.').next().unwrap_or_default().to_lowercase();
            let secret = [
                "token", "secret", "password", "auth_key", "api_key", "authkey",
            ];
            let secret = secret.iter().any(|word| name.contains(word));
            if secret && value.as_str().is_some_and(|text| !text.is_empty()) {
                *value = json!("<hidden>");
            }
        }
    }
    reply
}

/// The requests that the console offers, and whether each one changes the server.
pub fn requests() -> Vec<(&'static str, bool)> {
    Request::ALL
        .iter()
        .map(|request| (request.name(), request.changes_state()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::monitor::tests::FakeServer;
    use crate::poller::Watch;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    /// A dashboard of the server a, which relays to b. It knows them when this returns.
    fn dashboard() -> (Arc<Dashboard>, FakeServer) {
        dashboard_of(None)
    }

    fn dashboard_of(tailnet: Option<Tailnet>) -> (Arc<Dashboard>, FakeServer) {
        let server = FakeServer::start("a", &["b"]);
        let (sender, updates) = mpsc::channel();
        let second = Duration::from_secs(1);
        let watch = Watch::these(vec![server.endpoint.clone()], None);
        let poller = Poller::start(watch, None, second * 60, second * 5, sender);
        let facts = Facts {
            interval: 60.0,
            tailnet,
        };
        let dashboard = Dashboard::start(facts, poller, State::new(None, 1000), updates);
        let begin = Instant::now();
        let read = |state: &State| {
            let servers = &state.snapshot.servers;
            servers.len() == 2 && servers.iter().all(|s| s.lists_taken.is_some())
        };
        while !read(&lock(&dashboard.state)) {
            assert!(begin.elapsed() < second * 5, "the servers do not answer");
            std::thread::sleep(Duration::from_millis(5));
        }
        (dashboard, server)
    }

    fn section(this: &Dashboard, since: u64, name: &str) -> Option<Arc<Value>> {
        let changes = this.changes(since);
        let mut sections = changes.sections.into_iter();
        sections.find(|(found, _)| *found == name).map(|(_, s)| s)
    }

    #[test]
    fn the_files_are_checked_without_a_server() {
        let good = "version: 2.0\nname: w\ngraph:\n- a: {type: file}\n";
        let written = crate::native::workflow(good).unwrap();
        assert_eq!(written["document"]["name"], "w");
        let wrong = crate::native::workflow("version: 2.0\ngraph: []\n").unwrap_err();
        assert!(wrong.to_string().contains("name"), "{wrong}");
        let options = crate::configuration::options().unwrap();
        assert!(options.as_array().unwrap().len() > 20);
        assert!(crate::configuration::settings("capio: {cache: {lines: many}}").is_err());
    }

    #[test]
    fn the_state_has_the_servers_and_no_secret() {
        let (this, _server) = dashboard();
        let servers = section(&this, 0, "servers").unwrap();
        assert_eq!(servers[1]["node"], "b");
        assert_eq!(section(&this, 0, "apps").unwrap()[0]["app"], "app-a");
        let config = json!({"capio.control.token": "s3cret", "capio.x.auth_key": "k", "capio.x.api_key": "",
            "capio.name": "n"});
        let hidden = hide_if_config(Request::Config, config);
        assert_eq!(hidden["capio.control.token"], "<hidden>");
        assert_eq!(hidden["capio.x.auth_key"], "<hidden>");
        assert_eq!(hidden["capio.x.api_key"], "");
        assert_eq!(hidden["capio.name"], "n");
    }

    #[test]
    fn a_release_and_a_commit_reach_their_server() {
        let (this, server) = dashboard();
        let waits = [("b".to_string(), 3), ("b".to_string(), 99)];
        let outcomes = this.release(&waits);
        assert!(outcomes[0].ok);
        assert!(!outcomes[1].ok); // it never was there
        let files = [("b".into(), "/out".into()), ("b".into(), "/nope".into())];
        let outcomes = this.commit(&files);
        assert_eq!((outcomes[0].ok, outcomes[1].ok), (true, false));
        let requests = server.requests.lock().unwrap();
        let sent = |text: &str| requests.iter().filter(|r| r.starts_with(text)).count();
        assert_eq!(
            (sent("9 b 3"), sent("9 "), sent("8 b /out"), sent("8 ")),
            (1, 1, 1, 1)
        );
        let events = &lock(&this.state).events;
        assert!(
            events
                .iter()
                .any(|e| e.text.starts_with("Released app-b (10) from open of /in"))
        );
    }

    #[test]
    fn the_console_asks_before_it_changes_a_server() {
        let (this, server) = dashboard();
        let line = |request: &str, confirmed: bool| this.request("a", request, "3", confirmed);
        assert_eq!(line("info", false).unwrap()["workflow"], "wf");
        assert!(line("nonsense", false).unwrap_err().contains("no request"));
        assert!(line("RELEASE", false).unwrap_err().contains("confirm"));
        let releases = || {
            let requests = server.requests.lock().unwrap();
            requests.iter().filter(|r| r.starts_with("9 ")).count()
        };
        assert_eq!(releases(), 0);
        assert!(line("RELEASE", true).is_ok());
        assert_eq!(releases(), 1);
    }

    #[test]
    fn a_file_is_shown_by_blocks() {
        let (this, _server) = dashboard();
        let block = this.content("b", "/out", 0).unwrap();
        assert!(block.hex.starts_with("77686174"));
        assert_eq!(block.glyphs[19], "à");
    }

    #[test]
    fn the_tailnet_changes_only_if_it_may() {
        use crate::headscale::tests::fake;
        let expire = Change::Expire { id: 5 };
        let (this, _server) = dashboard();
        assert!(this.tailnet().unwrap_err().contains("--headscale"));

        let (api, _) = fake(Vec::new());
        let tag = String::new();
        let manages = false;
        let read_only = Some(Tailnet { api, tag, manages });
        let (this, _server) = dashboard_of(read_only);
        let refused = this.change_tailnet("node-5", &expire).unwrap_err();
        assert!(refused.contains("read-only"));

        let key = json!({"preAuthKey": {"key": "hskey-auth-abc-secret"}});
        let (api, serve) = fake(vec![(200, json!({})), (200, key)]);
        let (tag, manages) = ("tag:capio".to_string(), true);
        let (this, _server) = dashboard_of(Some(Tailnet { api, tag, manages }));
        let (done, _) = this.change_tailnet("node-5", &expire).unwrap();
        assert_eq!(done, "Expired the login of node-5");
        let create = Change::CreateKey {
            user: None,
            tags: vec!["tag:capio".into()],
            reusable: false,
            ephemeral: true,
            hours: 1,
        };
        let (_, key) = this.change_tailnet("", &create).unwrap();
        assert_eq!(key.as_deref(), Some("hskey-auth-abc-secret"));
        assert_eq!(serve.join().unwrap()[0], "POST /api/v1/node/5/expire");
        let events = section(&this, 0, "events").unwrap().to_string();
        assert!(events.contains("Created a join key"));
        assert!(!events.contains("secret"));
    }

    #[test]
    fn the_window_gets_everything_and_then_what_changes() {
        let (this, _server) = dashboard();
        let first = this.changes(0);
        assert!(first.sections.iter().any(|(name, _)| *name == "servers"));
        let (woken, wakes) = mpsc::channel();
        this.on_change(move || {
            let _ = woken.send(());
        });
        this.note(EventKind::Action, "", "something new");
        wakes.recv_timeout(Duration::from_secs(1)).unwrap();
        let second = this.changes(first.revision);
        let names: Vec<_> = second.sections.iter().map(|(name, _)| *name).collect();
        assert!(
            names.contains(&"events") && !names.contains(&"servers"),
            "{names:?}"
        );
        let events = section(&this, first.revision, "events").unwrap();
        assert_eq!(
            events.as_array().unwrap().last().unwrap()["text"],
            "something new"
        );
        assert!(this.changes(second.revision).sections.is_empty());
    }
}
