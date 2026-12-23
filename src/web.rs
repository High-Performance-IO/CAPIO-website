//! The web server of the dashboard: the page, the stream of what changes, and the actions.

use std::collections::BTreeMap;
use std::convert::Infallible;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use axum::extract::{DefaultBodyLimit, Path, Query, Request as HttpRequest, State as Shared};
use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::sse::{Event as Message, KeepAlive, Sse};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::{oneshot, watch};

use crate::content;
use crate::discover;
use crate::guard::{self, Guard};
use crate::headscale::{Change, Headscale};
use crate::manual;
use crate::native;
use crate::paths::{self, Field};
use crate::poller::{Command, Poller, Run, Update};
use crate::protocol::Request;
use crate::state::{EventKind, State};
use crate::view;

/// The files of the page. They are part of the program.
const PAGE: [(&str, &str, &str); 33] = [
    ("/", "text/html", include_str!("page/index.html")),
    ("/style.css", "text/css", include_str!("page/style.css")),
    ("/app.js", "text/javascript", include_str!("page/app.js")),
    (
        "/manual.js",
        "text/javascript",
        include_str!("page/manual.js"),
    ),
    (
        "/chart.js",
        "text/javascript",
        include_str!("page/chart.js"),
    ),
    ("/dom.js", "text/javascript", include_str!("page/dom.js")),
    (
        "/island.js",
        "text/javascript",
        include_str!("page/island.js"),
    ),
    ("/map.js", "text/javascript", include_str!("page/map.js")),
    (
        "/pager.js",
        "text/javascript",
        include_str!("page/pager.js"),
    ),
    (
        "/reply.js",
        "text/javascript",
        include_str!("page/reply.js"),
    ),
    ("/flow.js", "text/javascript", include_str!("page/flow.js")),
    (
        "/settings.js",
        "text/javascript",
        include_str!("page/settings.js"),
    ),
    (
        "/tailnet.js",
        "text/javascript",
        include_str!("page/tailnet.js"),
    ),
    (
        "/traffic.js",
        "text/javascript",
        include_str!("page/traffic.js"),
    ),
    (
        "/views.js",
        "text/javascript",
        include_str!("page/views.js"),
    ),
    (
        "/workflow.js",
        "text/javascript",
        include_str!("page/workflow.js"),
    ),
    ("/home.js", "text/javascript", include_str!("page/home.js")),
    ("/icon.svg", "image/svg+xml", include_str!("page/icon.svg")),
    (
        "/icons/capio.svg",
        "image/svg+xml",
        include_str!("page/icons/capio.svg"),
    ),
    (
        "/icons/capio-tools.svg",
        "image/svg+xml",
        include_str!("page/icons/capio-tools.svg"),
    ),
    (
        "/icons/capio-cl.svg",
        "image/svg+xml",
        include_str!("page/icons/capio-cl.svg"),
    ),
    (
        "/icons/pycapio.svg",
        "image/svg+xml",
        include_str!("page/icons/pycapio.svg"),
    ),
    (
        "/icons/calf.svg",
        "image/svg+xml",
        include_str!("page/icons/calf.svg"),
    ),
    (
        "/icons/monitor.svg",
        "image/svg+xml",
        include_str!("page/icons/monitor.svg"),
    ),
    (
        "/icons/configuration.svg",
        "image/svg+xml",
        include_str!("page/icons/configuration.svg"),
    ),
    (
        "/icons/manual.svg",
        "image/svg+xml",
        include_str!("page/icons/manual.svg"),
    ),
    (
        "/vendor/cose-base.js",
        "text/javascript",
        include_str!("page/vendor/cose-base.js"),
    ),
    (
        "/vendor/cytoscape-fcose.js",
        "text/javascript",
        include_str!("page/vendor/cytoscape-fcose.js"),
    ),
    (
        "/vendor/cytoscape.min.js",
        "text/javascript",
        include_str!("page/vendor/cytoscape.min.js"),
    ),
    (
        "/vendor/layout-base.js",
        "text/javascript",
        include_str!("page/vendor/layout-base.js"),
    ),
    (
        "/vendor/licenses.txt",
        "text/plain",
        include_str!("page/vendor/licenses.txt"),
    ),
    (
        "/vendor/uplot.min.css",
        "text/css",
        include_str!("page/vendor/uplot.min.css"),
    ),
    (
        "/vendor/uplot.min.js",
        "text/javascript",
        include_str!("page/vendor/uplot.min.js"),
    ),
];

/// How often the stream says something while nothing changes, so that the page knows it is alive.
const HEARTBEAT: Duration = Duration::from_secs(5);
/// The most that a request to the dashboard may hold.
const MAX_BODY: usize = 256 * 1024;
/// The most that a workflow or a configuration to check may be.
const MAX_FILE: usize = 4 * 1024 * 1024;

/// What does not change while the dashboard runs, for the page.
#[derive(Clone, Debug)]
pub struct Facts {
    /// Seconds between two refreshes.
    pub interval: f64,
    pub probe_bytes: u64,
    /// The servers given on the command line; none to follow the one that runs on this machine.
    pub endpoints: Vec<String>,
    /// Whether the page may choose, start and stop the servers of this machine.
    pub manages: bool,
    /// The tailnet to show, with `--headscale`.
    pub tailnet: Option<Tailnet>,
}

/// The tailnet that the dashboard shows.
#[derive(Clone, Debug)]
pub struct Tailnet {
    pub api: Headscale,
    /// The tag of the CAPIO servers there; empty if they have none.
    pub tag: String,
    /// Whether the page may change it.
    pub manages: bool,
}

/// The sections as they were last written, each with the revision when it changed.
#[derive(Default)]
struct Board {
    revision: u64,
    sections: BTreeMap<&'static str, (u64, Arc<str>)>,
}

/// The dashboard: what it knows, and who asks the servers.
pub struct Dashboard {
    guard: Guard,
    facts: Facts,
    poller: Poller,
    state: Mutex<State>,
    board: Mutex<Board>,
    /// The revision of the board: the open pages wait for it to change.
    revision: watch::Sender<u64>,
    /// How many pages are open.
    watchers: AtomicUsize,
}

/// Lock `mutex`. A thread that panicked while it held the lock does not take the dashboard down.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Dashboard {
    /// A dashboard that applies `updates`, those of `poller`, in a thread of its own.
    pub fn start(
        guard: Guard,
        facts: Facts,
        poller: Poller,
        state: State,
        updates: Receiver<Update>,
    ) -> Arc<Dashboard> {
        let dashboard = Arc::new(Dashboard {
            guard,
            facts,
            poller,
            state: Mutex::new(state),
            board: Mutex::default(),
            revision: watch::Sender::new(0),
            watchers: AtomicUsize::new(0),
        });
        dashboard.publish(true);
        let this = dashboard.clone();
        std::thread::spawn(move || {
            while let Ok(update) = updates.recv() {
                let heavy = matches!(update, Update::Snapshot(_));
                let watched = this.watchers.load(Ordering::Relaxed) > 0;
                let command = lock(&this.state).update(update, watched);
                if let Some(command) = command {
                    this.poller.send(command);
                }
                this.publish(heavy);
            }
        });
        dashboard
    }

    /// Write the sections that may have changed, all of them if `heavy`, and tell the open pages.
    fn publish(&self, heavy: bool) {
        let mut board = lock(&self.board);
        let next = board.revision + 1;
        let mut changed = false;
        {
            let state = lock(&self.state);
            let names = view::LIGHT.iter();
            for name in names.chain(view::HEAVY.iter().filter(|_| heavy)) {
                let text = view::section(&state, name).to_string();
                if board
                    .sections
                    .get(name)
                    .is_none_or(|(_, old)| **old != *text)
                {
                    board.sections.insert(name, (next, text.into()));
                    changed = true;
                }
            }
        }
        if changed {
            board.revision = next;
            self.revision.send_replace(next);
        }
    }

    /// The sections that changed after the revision `since`, as JSON, and the revision they are of.
    fn changes(&self, since: u64) -> (u64, String) {
        let board = lock(&self.board);
        let sections: Vec<String> = board
            .sections
            .iter()
            .filter(|(_, (revision, _))| *revision > since)
            .map(|(name, (_, text))| format!("\"{name}\":{text}"))
            .collect();
        let now = crate::format::now_ms();
        let text = format!("{{\"now_ms\":{now},{}}}", sections.join(","));
        let text = if sections.is_empty() {
            format!("{{\"now_ms\":{now}}}")
        } else {
            text
        };
        (board.revision, text)
    }

    fn note(&self, kind: EventKind, node: &str, text: impl Into<String>) {
        lock(&self.state).note(kind, node, text);
        self.publish(false);
    }

    /// Run a request on the server `node`: its reply, or what went wrong.
    async fn ask(&self, node: &str, request: Request, args: String) -> Result<Value, String> {
        let (answer, reply) = oneshot::channel();
        self.poller.send(Command::Run(Run {
            node: node.to_string(),
            request,
            args,
            answer,
        }));
        reply
            .await
            .unwrap_or_else(|_| Err("the monitor is ending".into()))
    }

    /// Run a request that changes a server, and write what came of it among the events.
    async fn act(&self, node: &str, request: Request, args: String, what: String) -> Outcome {
        let result = self.ask(node, request, args).await;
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

    /// Refuse what is only for a dashboard that listens on this machine alone.
    fn check_manages(&self) -> Result<(), Failure> {
        if self.facts.manages {
            return Ok(());
        }
        let text = "The dashboard listens on the network, so it does not start, stop or choose the \
                    servers of its machine.";
        Err(Failure(StatusCode::FORBIDDEN, text.into()))
    }
}

/// What came of an action, for people.
#[derive(serde::Serialize)]
struct Outcome {
    ok: bool,
    text: String,
}

/// A request that failed: the page shows the text.
struct Failure(StatusCode, String);

impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        (self.0, Json(json!({"error": self.1}))).into_response()
    }
}

impl From<String> for Failure {
    fn from(text: String) -> Failure {
        Failure(StatusCode::UNPROCESSABLE_ENTITY, text)
    }
}

type Answer = Result<Json<Value>, Failure>;
type App = Shared<Arc<Dashboard>>;

/// The addresses of the dashboard, with their checks.
pub fn router(dashboard: Arc<Dashboard>) -> Router {
    let tools = Router::new()
        .route("/workflow", post(write_workflow))
        .route("/options", get(server_options))
        .route("/settings", post(read_settings).put(write_settings))
        .layer(DefaultBodyLimit::max(MAX_FILE));
    let api = Router::new()
        .nest("/tools", tools)
        .route("/facts", get(facts))
        .route("/state", get(whole_state))
        .route("/stream", get(stream))
        .route("/traffic", get(traffic))
        .route("/files", post(files))
        .route("/file", get(file))
        .route("/refresh", post(refresh))
        .route("/release", post(release))
        .route("/commit", post(commit))
        .route("/measure", post(measure))
        .route("/request", post(request))
        .route("/config", get(config))
        .route("/content", get(read_content))
        .route("/paths", get(guess_paths).post(complete_path))
        .route("/connect", post(connect))
        .route("/start", post(start))
        .route("/stop", post(stop))
        .route("/tailnet", get(tailnet).post(change_tailnet))
        .layer(middleware::from_fn_with_state(dashboard.clone(), check_api));
    let mut page = Router::new();
    for (path, kind, text) in PAGE {
        let kind = HeaderValue::from_str(&format!("{kind}; charset=utf-8"));
        let headers = [(header::CONTENT_TYPE, kind.expect("a plain type"))];
        page = page.route(path, get(async move || (headers, text)));
    }
    page.route(
        "/manual/",
        get(async || Redirect::temporary("/manual/index.html")),
    )
    .route("/manual/{*name}", get(read_manual))
    .layer(middleware::from_fn_with_state(
        dashboard.clone(),
        check_page,
    ))
    .nest("/api", api)
    .layer(DefaultBodyLimit::max(MAX_BODY))
    .layer(middleware::map_response(async |mut response: Response| {
        guard::protect(response.headers_mut());
        response
    }))
    .with_state(dashboard)
}

/// A page of the manual. It needs no token: the manual is public.
async fn read_manual(Path(name): Path<String>) -> Response {
    let Some((kind, content)) = manual::find(&name) else {
        return (StatusCode::NOT_FOUND, "The manual has no such page.").into_response();
    };
    let headers = [
        (header::CONTENT_TYPE, kind),
        (header::CONTENT_ENCODING, "gzip"),
        (header::CONTENT_SECURITY_POLICY, guard::MANUAL_POLICY),
        (header::X_FRAME_OPTIONS, "SAMEORIGIN"),
    ];
    (headers, content).into_response()
}

async fn check_page(Shared(this): App, request: HttpRequest, next: Next) -> Response {
    match this.guard.check_page(request.headers()) {
        Ok(()) => next.run(request).await,
        Err((status, text)) => (status, text).into_response(),
    }
}

async fn check_api(Shared(this): App, request: HttpRequest, next: Next) -> Response {
    match this.guard.check_api(request.headers()) {
        Ok(()) => next.run(request).await,
        Err((status, text)) => Failure(status, text.into()).into_response(),
    }
}

// ---- the files of a workflow: nothing here needs a server

/// The content of a file that the page has.
#[derive(Deserialize)]
struct Content {
    text: String,
}

/// Run `work`, of the native part, where it does not hold the other requests.
async fn native<T: Send + 'static>(
    work: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
) -> Result<T, Failure> {
    let result = tokio::task::spawn_blocking(work)
        .await
        .map_err(|error| error.to_string())?;
    result.map_err(|error| Failure::from(error.to_string()))
}

/// Check a CAPIO-CL document, and write it as CAPIO-CL does.
async fn write_workflow(Json(content): Json<Content>) -> Answer {
    native(move || native::workflow(&content.text))
        .await
        .map(Json)
}

async fn server_options() -> Answer {
    native(native::options).await.map(Json)
}

/// The settings of a configuration file.
async fn read_settings(Json(content): Json<Content>) -> Answer {
    native(move || native::settings(&content.text))
        .await
        .map(Json)
}

/// The configuration file with the given settings.
async fn write_settings(Json(settings): Json<BTreeMap<String, String>>) -> Answer {
    let yaml =
        native(move || native::compose(settings.iter().map(|(k, v)| (k.as_str(), v.clone()))));
    Ok(Json(json!({"yaml": yaml.await?})))
}

// ---- what the dashboard knows

async fn facts(Shared(this): App) -> Json<Value> {
    let requests: Vec<Value> = Request::ALL
        .iter()
        .map(|request| json!({"name": request.name(), "changes": request.changes_state()}))
        .collect();
    Json(json!({
        "version": env!("CARGO_PKG_VERSION"),
        "interval": this.facts.interval,
        "probe_bytes": this.facts.probe_bytes,
        "endpoints": this.facts.endpoints,
        "manages": this.facts.manages,
        "tailnet": this.facts.tailnet.as_ref().map(|tailnet| json!({
            "url": tailnet.api.url(), "tag": tailnet.tag, "manages": tailnet.manages,
        })),
        "requests": requests,
        "block": content::BLOCK,
        "manual": manual::is_here(),
    }))
}

/// Everything at once, for scripts.
async fn whole_state(Shared(this): App) -> Response {
    let json = HeaderValue::from_static("application/json");
    ([(header::CONTENT_TYPE, json)], this.changes(0).1).into_response()
}

/// An open page. It counts as one until it is dropped.
struct Watcher(Arc<Dashboard>);

impl Watcher {
    fn new(dashboard: Arc<Dashboard>) -> Watcher {
        dashboard.watchers.fetch_add(1, Ordering::Relaxed);
        Watcher(dashboard)
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        self.0.watchers.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Everything, and then each section that changes.
async fn stream(Shared(this): App) -> impl IntoResponse {
    let revision = this.revision.subscribe();
    let begin = (Watcher::new(this), revision, None);
    let messages = futures_util::stream::unfold(begin, async |(watcher, mut revision, seen)| {
        if seen.is_some() {
            revision.changed().await.ok()?;
        }
        revision.mark_unchanged();
        let (at, text) = watcher.0.changes(seen.unwrap_or(0));
        let message = Message::default().data(text);
        Some((Ok::<_, Infallible>(message), (watcher, revision, Some(at))))
    });
    Sse::new(messages).keep_alive(KeepAlive::new().interval(HEARTBEAT).text("alive"))
}

/// A page of the files.
async fn files(Shared(this): App, Json(query): Json<crate::files::Query>) -> Json<Value> {
    Json(crate::files::page(&lock(&this.state), &query))
}

#[derive(Deserialize)]
struct FileAt {
    node: String,
    path: String,
    memory: Option<bool>,
}

/// One file, or null.
async fn file(Shared(this): App, Query(at): Query<FileAt>) -> Json<Value> {
    let state = lock(&this.state);
    Json(crate::files::one(&state, &at.node, &at.path, at.memory))
}

async fn traffic(Shared(this): App) -> Json<Value> {
    Json(view::traffic(&lock(&this.state)))
}

async fn refresh(Shared(this): App) -> Json<Value> {
    this.poller.send(Command::Refresh);
    Json(json!({}))
}

// ---- the requests to the servers

#[derive(Deserialize)]
struct Wait {
    node: String,
    id: u64,
}

/// Release blocked apps: the server answers them now.
async fn release(Shared(this): App, Json(waits): Json<Vec<Wait>>) -> Json<Vec<Outcome>> {
    let mut outcomes = Vec::new();
    for Wait { node, id } in waits {
        let what = {
            let state = lock(&this.state);
            let mut waiters = state.waiters();
            let waiter = waiters.find(|(on, waiter)| *on == node && waiter.id == id);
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
            Some((true, what)) => {
                let args = id.to_string();
                this.act(&node, Request::Release, args, what).await
            }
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
    Json(outcomes)
}

#[derive(Deserialize)]
struct FileOf {
    node: String,
    path: String,
}

/// Commit files, each on a server that holds it: a commit anywhere else wakes nobody.
async fn commit(Shared(this): App, Json(files): Json<Vec<FileOf>>) -> Json<Vec<Outcome>> {
    let mut outcomes = Vec::new();
    for FileOf { node, path } in files {
        let held = lock(&this.state)
            .snapshot
            .server(&node)
            .is_some_and(|server| {
                let memory = server
                    .files
                    .memory
                    .iter()
                    .any(|f| f.path == path && !f.committed);
                memory
                    || server
                        .files
                        .fs
                        .iter()
                        .any(|f| f.path == path && !f.committed)
            });
        outcomes.push(if held {
            let what = format!("Committed {path}");
            this.act(&node, Request::Commit, path, what).await
        } else {
            Outcome {
                ok: false,
                text: format!("{node} holds no {path} that is still to be committed."),
            }
        });
    }
    Json(outcomes)
}

/// Measure links, given as pairs of servers; all of them if there are none.
async fn measure(Shared(this): App, Json(links): Json<Vec<(String, String)>>) -> Answer {
    let command = lock(&this.state).measure(links)?;
    this.poller.send(command);
    this.publish(false);
    Ok(Json(json!({})))
}

#[derive(Deserialize)]
struct Line {
    node: String,
    request: String,
    #[serde(default)]
    args: String,
    /// The user confirmed a request that changes the server.
    #[serde(default)]
    confirmed: bool,
}

/// Any request, as the console sends them.
async fn request(Shared(this): App, Json(line): Json<Line>) -> Answer {
    let request = Request::parse(&line.request)
        .ok_or_else(|| format!("There is no request {}.", line.request))?;
    let args = line.args.trim().to_string();
    if !request.changes_state() {
        let reply = this.ask(&line.node, request, args).await?;
        return Ok(Json(hide_if_config(request, reply)));
    }
    if !line.confirmed {
        let text = format!("{} changes the server: confirm it first.", request.name());
        return Err(Failure(StatusCode::CONFLICT, text));
    }
    let what = format!("{} {args}", request.name());
    let outcome = this.act(&line.node, request, args, what).await;
    if outcome.ok {
        Ok(Json(json!({"done": outcome.text})))
    } else {
        Err(outcome.text.into())
    }
}

#[derive(Deserialize)]
struct Node {
    node: String,
}

async fn config(Shared(this): App, Query(Node { node }): Query<Node>) -> Answer {
    let reply = this.ask(&node, Request::Config, String::new()).await?;
    Ok(Json(hide_if_config(Request::Config, reply)))
}

/// The configuration without its secrets. The server hides them already; the page must not get one
/// even if a server does not.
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

#[derive(Deserialize)]
struct Place {
    node: String,
    path: String,
    #[serde(default)]
    offset: u64,
}

/// A block of what a file holds. The server gives what it has: this blocks no app.
async fn read_content(Shared(this): App, Query(place): Query<Place>) -> Result<Response, Failure> {
    let (start, args) = content::request(place.offset, &place.path);
    let reply = this.ask(&place.node, Request::Read, args).await;
    let reply = reply.map_err(|error| {
        if error.contains("invalid request code") {
            let node = &place.node;
            format!("{node} runs a CAPIO that cannot show files yet: update it and start it again.")
        } else {
            error
        }
    })?;
    let block = content::block(start, reply).map_err(|error| format!("{error:#}"))?;
    Ok(Json(block).into_response())
}

// ---- the servers of this machine

/// The paths to start with in the form that looks for CAPIO.
async fn guess_paths(Shared(this): App) -> Answer {
    this.check_manages()?;
    let (server, config) = paths::guess();
    Ok(Json(json!({"server": server, "config": config})))
}

#[derive(Deserialize)]
struct Typed {
    field: Field,
    text: String,
}

/// What a path that is being typed can become.
async fn complete_path(Shared(this): App, Json(typed): Json<Typed>) -> Answer {
    this.check_manages()?;
    let (text, names) = paths::complete(&typed.text, typed.field);
    let directory = typed
        .text
        .rfind('/')
        .map_or("", |slash| &typed.text[..=slash]);
    let names = names.iter().map(|name| format!("{directory}{name}"));
    Ok(Json(
        json!({"text": text, "paths": names.collect::<Vec<_>>()}),
    ))
}

/// Where to connect: a server that runs here, or where a configuration says.
#[derive(Deserialize)]
#[serde(untagged)]
enum Where {
    Socket { socket: PathBuf },
    Paths { server: String, config: String },
}

async fn connect(Shared(this): App, Json(place): Json<Where>) -> Answer {
    this.check_manages()?;
    let text = match place {
        Where::Socket { socket } => {
            let known = discover::instances();
            if !known.iter().any(|i| i.socket.as_ref() == Some(&socket)) {
                return Err("This server does not run any more.".to_string().into());
            }
            let text = format!("Connecting to {}", socket.display());
            this.poller.send(Command::Choose(socket));
            text
        }
        Where::Paths { server, config } => {
            let (server, config) = paths::check(&server, &config)?;
            let (answer, reply) = oneshot::channel();
            this.poller.send(Command::Locate {
                server,
                config,
                answer,
            });
            let place = reply.await.map_err(|error| error.to_string())??;
            format!("The dashboard connects to {place} as soon as a server answers there.")
        }
    };
    Ok(Json(json!({"done": text})))
}

#[derive(Deserialize)]
struct Paths {
    server: String,
    config: String,
}

/// Start a server on this machine.
async fn start(Shared(this): App, Json(typed): Json<Paths>) -> Answer {
    this.check_manages()?;
    let (server, config) = paths::check(&typed.server, &typed.config)?;
    let (answer, reply) = oneshot::channel();
    this.poller.send(Command::Start {
        server,
        config,
        answer,
    });
    let result = reply.await.map_err(|error| error.to_string())?;
    match &result {
        Ok(text) => this.note(EventKind::Action, "", text.clone()),
        Err(text) => this.note(EventKind::Problem, "", text.clone()),
    }
    Ok(Json(json!({"done": result?})))
}

#[derive(Deserialize)]
struct Process {
    pid: u32,
}

/// Stop a server of this machine.
async fn stop(Shared(this): App, Json(Process { pid }): Json<Process>) -> Answer {
    this.check_manages()?;
    discover::stop(pid, &discover::instances())?;
    let text = format!("Asked capio_server (pid {pid}) to stop");
    this.note(EventKind::Action, "", text.clone());
    Ok(Json(json!({"done": text})))
}

// ---- the tailnet

impl Dashboard {
    fn tailnet(&self) -> Result<&Tailnet, Failure> {
        self.facts.tailnet.as_ref().ok_or_else(|| {
            let text = "The dashboard shows no tailnet: start it with --headscale.";
            Failure(StatusCode::NOT_FOUND, text.into())
        })
    }
}

/// Ask Headscale something, away from the threads that serve the page.
async fn ask_headscale<T: Send + 'static>(
    api: &Headscale,
    work: impl FnOnce(&Headscale) -> anyhow::Result<T> + Send + 'static,
) -> Result<T, String> {
    let api = api.clone();
    let result = tokio::task::spawn_blocking(move || work(&api)).await;
    let result = result.map_err(|error| error.to_string())?;
    result.map_err(|error| format!("{error:#}"))
}

/// The machines, the join keys and the users of the tailnet.
async fn tailnet(Shared(this): App) -> Answer {
    let api = &this.tailnet()?.api;
    Ok(Json(ask_headscale(api, Headscale::overview).await?))
}

#[derive(Deserialize)]
struct TailnetChange {
    /// The name of the machine that changes, for the events.
    #[serde(default)]
    machine: String,
    #[serde(flatten)]
    change: Change,
}

/// Change the tailnet. A new join key is in the answer, and nowhere else.
async fn change_tailnet(Shared(this): App, Json(asked): Json<TailnetChange>) -> Answer {
    let tailnet = this.tailnet()?;
    if !tailnet.manages {
        let text = "The tailnet is read-only here: start the dashboard with --headscale-manage, on \
                    this machine alone.";
        return Err(Failure(StatusCode::FORBIDDEN, text.into()));
    }
    let done = asked.change.done(&asked.machine);
    let result = ask_headscale(&tailnet.api, move |api| api.apply(&asked.change)).await;
    match &result {
        Ok(_) => this.note(EventKind::Action, "", done.clone()),
        Err(error) => this.note(
            EventKind::Problem,
            "",
            format!("Change of the tailnet failed: {error}"),
        ),
    }
    this.poller.send(Command::Refresh);
    Ok(Json(json!({"done": done, "key": result?})))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::monitor::tests::FakeServer;
    use crate::poller::Watch;
    use axum::body::{Body, to_bytes};
    use futures_util::StreamExt;
    use std::sync::mpsc;
    use std::time::Instant;
    use tower::ServiceExt;

    const TOKEN: &str = "a token for the tests";

    /// A dashboard of the server a, which relays to b. It knows them when this returns.
    fn dashboard(manages: bool) -> (Arc<Dashboard>, FakeServer) {
        dashboard_of(manages, None)
    }

    fn dashboard_of(manages: bool, tailnet: Option<Tailnet>) -> (Arc<Dashboard>, FakeServer) {
        let server = FakeServer::start("a", &["b"]);
        let (sender, updates) = mpsc::channel();
        let second = Duration::from_secs(1);
        let watch = Watch::These(vec![server.target()]);
        let poller = Poller::start(watch, None, second * 60, second * 5, sender);
        let facts = Facts {
            interval: 60.0,
            probe_bytes: 1000,
            endpoints: Vec::new(),
            manages,
            tailnet,
        };
        let guard = Guard::new(TOKEN.into(), Vec::new());
        let dashboard = Dashboard::start(guard, facts, poller, State::new(None, 1000), updates);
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

    /// Send a request, with the token if `known`: the status, and the JSON or the text.
    async fn send(
        this: &Arc<Dashboard>,
        known: bool,
        path: &str,
        body: Option<Value>,
    ) -> (u16, Value) {
        let mut request = HttpRequest::builder()
            .uri(path)
            .header("host", "127.0.0.1:7780");
        if known {
            request = request.header("authorization", format!("Bearer {TOKEN}"));
        }
        let request = match body {
            Some(body) => request
                .method("POST")
                .header("content-type", "application/json")
                .body(Body::from(body.to_string())),
            None => request.body(Body::empty()),
        };
        let response = router(this.clone())
            .oneshot(request.unwrap())
            .await
            .unwrap();
        let status = response.status().as_u16();
        let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let text = String::from_utf8(bytes.to_vec()).unwrap();
        (status, serde_json::from_str(&text).unwrap_or(json!(text)))
    }

    #[test]
    fn the_files_are_checked_without_a_server() {
        let (this, _server) = dashboard(false);
        block_on(async {
            let good = json!({"text": "version: 2.0\nname: w\ngraph:\n- a: {type: file}\n"});
            let (status, _) = send(&this, false, "/api/tools/workflow", Some(good.clone())).await;
            assert_eq!(status, 401);
            let (status, written) = send(&this, true, "/api/tools/workflow", Some(good)).await;
            assert_eq!(status, 200, "{written}");
            assert_eq!(written["document"]["name"], "w");
            let wrong = json!({"text": "version: 2.0\ngraph: []\n"});
            let (status, answer) = send(&this, true, "/api/tools/workflow", Some(wrong)).await;
            assert_eq!(status, 422);
            assert!(answer["error"].as_str().unwrap().contains("name"));

            let (status, options) = send(&this, true, "/api/tools/options", None).await;
            assert_eq!(status, 200);
            assert!(options.as_array().unwrap().len() > 20);
            let wrong = json!({"text": "capio: {cache: {lines: many}}"});
            let (status, answer) = send(&this, true, "/api/tools/settings", Some(wrong)).await;
            assert_eq!(status, 422, "{answer}");
        });
    }

    fn block_on<T>(work: impl Future<Output = T>) -> T {
        tokio::runtime::Runtime::new().unwrap().block_on(work)
    }

    #[test]
    fn nothing_but_the_page_shows_without_the_token() {
        let (this, server) = dashboard(true);
        let before = server.requests.lock().unwrap().len();
        block_on(async {
            for (path, _, text) in PAGE {
                assert_eq!(send(&this, false, path, None).await.0, 200, "{path}");
                assert!(!text.contains(TOKEN));
            }
            for path in [
                "facts",
                "state",
                "stream",
                "config?node=a",
                "content?node=a&path=/f",
                "paths",
                "tailnet",
            ] {
                let path = format!("/api/{path}");
                assert_eq!(send(&this, false, &path, None).await.0, 401, "{path}");
            }
            for path in [
                "refresh", "release", "commit", "measure", "request", "paths", "connect", "start",
                "stop", "tailnet",
            ] {
                let path = format!("/api/{path}");
                let (status, _) = send(&this, false, &path, Some(json!([]))).await;
                assert_eq!(status, 401, "{path}");
            }
        });
        assert_eq!(server.requests.lock().unwrap().len(), before);
    }

    #[test]
    fn the_manual_needs_no_token_and_only_the_dashboard_frames_it() {
        let (this, _server) = dashboard(false);
        let get = |path: &str| {
            let request = HttpRequest::builder().uri(path).header("host", "localhost");
            let request = request.body(Body::empty()).unwrap();
            block_on(router(this.clone()).oneshot(request)).unwrap()
        };
        let policy = |response: &Response| {
            let policy = response.headers()[header::CONTENT_SECURITY_POLICY].to_str();
            policy.unwrap().to_string()
        };
        assert!(policy(&get("/")).contains("frame-ancestors 'none'"));
        assert_eq!(get("/manual/").status(), 307);
        assert_eq!(get("/manual/no_such_page.html").status(), 404);
        let page = get("/manual/index.html");
        assert_eq!(page.status() == 200, manual::is_here());
        if manual::is_here() {
            assert!(policy(&page).contains("frame-ancestors 'self'"));
            assert_eq!(page.headers()[header::X_FRAME_OPTIONS], "SAMEORIGIN");
            assert_eq!(page.headers()[header::CONTENT_ENCODING], "gzip");
        }
    }

    #[test]
    fn other_sites_are_refused_even_with_the_token() {
        let (this, _server) = dashboard(true);
        let status = |path: &str, host: &str, origin: Option<&str>| {
            let mut request = HttpRequest::builder()
                .uri(path)
                .header("host", host)
                .header("authorization", format!("Bearer {TOKEN}"));
            if let Some(origin) = origin {
                request = request.header("origin", origin);
            }
            let request = request.body(Body::empty()).unwrap();
            let response = block_on(router(this.clone()).oneshot(request)).unwrap();
            let headers = response.headers();
            assert!(headers.contains_key(header::CONTENT_SECURITY_POLICY));
            assert!(!headers.contains_key(header::ACCESS_CONTROL_ALLOW_ORIGIN));
            response.status().as_u16()
        };
        assert_eq!(status("/api/state", "localhost:7780", None), 200);
        assert_eq!(status("/api/state", "evil.example:7780", None), 421);
        assert_eq!(status("/", "evil.example:7780", None), 421);
        let evil = Some("http://evil.example");
        assert_eq!(status("/api/state", "localhost:7780", evil), 403);
        let own = Some("http://localhost:7780");
        assert_eq!(status("/api/state", "localhost:7780", own), 200);
    }

    #[test]
    fn the_state_has_the_servers_and_no_secret() {
        let (this, _server) = dashboard(true);
        let (status, state) = block_on(send(&this, true, "/api/state", None));
        assert_eq!(status, 200);
        assert_eq!(state["servers"][1]["node"], "b");
        assert_eq!(state["apps"][0]["app"], "app-a");
        assert!(!state.to_string().contains(TOKEN));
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
        let (this, server) = dashboard(true);
        block_on(async {
            let waits = json!([{"node": "b", "id": 3}, {"node": "b", "id": 99}]);
            let (status, outcomes) = send(&this, true, "/api/release", Some(waits)).await;
            assert_eq!(status, 200);
            assert_eq!(outcomes[0]["ok"], true);
            assert_eq!(outcomes[1]["ok"], false); // it never was there
            let files = json!([{"node": "b", "path": "/out"}, {"node": "b", "path": "/nope"}]);
            let (_, outcomes) = send(&this, true, "/api/commit", Some(files)).await;
            assert_eq!(
                (&outcomes[0]["ok"], &outcomes[1]["ok"]),
                (&json!(true), &json!(false))
            );
        });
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
        let (this, server) = dashboard(true);
        let line = |request: &str, confirmed: bool| {
            let line =
                json!({"node": "a", "request": request, "args": "3", "confirmed": confirmed});
            block_on(send(&this, true, "/api/request", Some(line)))
        };
        assert_eq!(line("info", false).1["workflow"], "wf");
        assert_eq!(line("nonsense", false).0, 422);
        assert_eq!(line("RELEASE", false).0, 409);
        let releases = || {
            let requests = server.requests.lock().unwrap();
            requests.iter().filter(|r| r.starts_with("9 ")).count()
        };
        assert_eq!(releases(), 0);
        assert_eq!(line("RELEASE", true).0, 200);
        assert_eq!(releases(), 1);
    }

    #[test]
    fn a_file_is_shown_by_blocks() {
        let (this, _server) = dashboard(true);
        let (status, block) = block_on(send(&this, true, "/api/content?node=b&path=/out", None));
        assert_eq!(status, 200);
        assert!(block["hex"].as_str().unwrap().starts_with("77686174"));
        assert_eq!(block["glyphs"][19], "à");
    }

    #[test]
    fn a_dashboard_on_the_network_does_not_manage_the_machine() {
        let (this, _server) = dashboard(false);
        block_on(async {
            let paths = json!({"server": "/bin/true", "config": "/etc/hostname"});
            for (path, body) in [
                ("/api/start", paths.clone()),
                ("/api/connect", paths),
                ("/api/stop", json!({"pid": 1})),
                ("/api/paths", json!({"field": "server", "text": "/"})),
            ] {
                assert_eq!(send(&this, true, path, Some(body)).await.0, 403, "{path}");
            }
            assert_eq!(send(&this, true, "/api/paths", None).await.0, 403);
        });
    }

    #[test]
    fn only_a_capio_server_can_be_stopped() {
        let (this, _server) = dashboard(true);
        let own = json!({"pid": std::process::id()});
        let (status, answer) = block_on(send(&this, true, "/api/stop", Some(own)));
        assert_eq!(status, 422);
        assert!(
            answer["error"]
                .as_str()
                .unwrap()
                .contains("no capio_server")
        );
    }

    #[test]
    fn the_tailnet_changes_only_if_it_may() {
        use crate::headscale::tests::fake;
        let expire = json!({"change": "expire", "id": 5, "machine": "node-5"});
        let (this, _server) = dashboard(true);
        assert_eq!(block_on(send(&this, true, "/api/tailnet", None)).0, 404);

        let (api, _) = fake(Vec::new());
        let tag = String::new();
        let manages = false;
        let read_only = Some(Tailnet { api, tag, manages });
        let (this, _server) = dashboard_of(true, read_only);
        let change = Some(expire.clone());
        assert_eq!(block_on(send(&this, true, "/api/tailnet", change)).0, 403);

        let key = json!({"preAuthKey": {"key": "hskey-auth-abc-secret"}});
        let (api, serve) = fake(vec![(200, json!({})), (200, key)]);
        let (tag, manages) = ("tag:capio".to_string(), true);
        let (this, _server) = dashboard_of(true, Some(Tailnet { api, tag, manages }));
        let (status, answer) = block_on(send(&this, true, "/api/tailnet", Some(expire)));
        assert_eq!(status, 200);
        assert_eq!(answer["done"], "Expired the login of node-5");
        let create = json!({"change": "create_key", "user": null, "tags": ["tag:capio"],
            "reusable": false, "ephemeral": true, "hours": 1});
        let (_, answer) = block_on(send(&this, true, "/api/tailnet", Some(create)));
        assert_eq!(answer["key"], "hskey-auth-abc-secret");
        assert_eq!(serve.join().unwrap()[0], "POST /api/v1/node/5/expire");
        let (_, facts) = block_on(send(&this, true, "/api/facts", None));
        assert_eq!(facts["tailnet"]["tag"], "tag:capio");
        let (_, state) = block_on(send(&this, true, "/api/state", None));
        assert!(state.to_string().contains("Created a join key"));
        assert!(!format!("{state}{facts}").contains("secret"));
        assert!(!format!("{state}{facts}").contains("k3y"));
    }

    #[test]
    fn the_stream_sends_everything_and_then_what_changes() {
        let (this, _server) = dashboard(true);
        block_on(async {
            let request = HttpRequest::builder()
                .uri("/api/stream")
                .header("host", "localhost")
                .header("authorization", format!("Bearer {TOKEN}"))
                .body(Body::empty())
                .unwrap();
            let response = router(this.clone()).oneshot(request).await.unwrap();
            let mut body = response.into_body().into_data_stream();
            let mut next = async || {
                let bytes = tokio::time::timeout(Duration::from_secs(5), body.next()).await;
                let text = String::from_utf8(bytes.unwrap().unwrap().unwrap().to_vec()).unwrap();
                let data = text.strip_prefix("data: ").unwrap().trim().to_string();
                serde_json::from_str::<Value>(&data).unwrap()
            };
            let first = next().await;
            assert_eq!(first["servers"].as_array().unwrap().len(), 2);
            assert_eq!(this.watchers.load(Ordering::Relaxed), 1);
            this.note(EventKind::Action, "", "something new");
            let second = next().await;
            assert_eq!(second["events"][0]["text"], "something new");
            assert!(second.get("servers").is_none());
            drop(body);
            assert_eq!(this.watchers.load(Ordering::Relaxed), 0);
        });
    }
}
