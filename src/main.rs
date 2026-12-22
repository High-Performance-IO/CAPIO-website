//! capio-monitor: watch and steer the CAPIO servers of a workflow, from a terminal.

mod app;
mod config;
mod console;
mod content;
mod discover;
mod format;
mod headscale;
mod launch;
mod layout;
mod locate;
mod map;
mod matrix;
mod model;
mod monitor;
mod poller;
mod protocol;
mod table;
mod theme;
mod ui;
mod views;

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{
    self, DisableMouseCapture, EnableMouseCapture, Event, KeyEventKind,
};
use ratatui::crossterm::execute;
use serde_json::Value;

use crate::app::App;
use crate::config::CapioConfig;
use crate::monitor::{Monitor, Target};
use crate::poller::{HeadscaleSource, Poller, Update, Watch};
use crate::protocol::{Endpoint, Request};

#[derive(Parser, Debug)]
#[command(version, about = "Watch and steer the CAPIO servers of a workflow")]
struct Cli {
    /// The capio.yaml of the workflow, for when no server runs on this machine: it tells where
    /// the servers listen, their token and their Headscale
    #[arg(short, long)]
    config: Option<PathBuf>,

    /// The capio_server that resolves --config (with --print-config-json)
    #[arg(long, default_value = "capio_server")]
    capio_server: String,

    /// Override a setting of --config, as capio_server -o does
    #[arg(short = 'o', long = "set", value_name = "KEY=VALUE")]
    overrides: Vec<String>,

    /// Where a server listens: unix:/path, /path or host:port. May be repeated (default: the
    /// server that runs on this machine, or else what --config says)
    #[arg(short, long = "endpoint")]
    endpoints: Vec<String>,

    /// The token of the control service, if the servers have one (default: from --config)
    #[arg(short, long, env = "CAPIO_CONTROL_TOKEN", hide_env_values = true)]
    token: Option<String>,

    /// Also list the machines of the tailnet, and reach their servers there if they set
    /// capio.control.tailnet_port. Needs the API key of Headscale; the rest comes from the server
    #[arg(long)]
    headscale: bool,

    /// The API key of Headscale, for --headscale
    #[arg(long, env = "CAPIO_HEADSCALE_API_KEY", hide_env_values = true)]
    headscale_api_key: Option<String>,

    /// Seconds between two refreshes
    #[arg(short, long, default_value_t = 2.0)]
    interval: f64,

    /// Seconds a request waits for its reply
    #[arg(long, default_value_t = 10.0)]
    timeout: f64,

    /// Bytes of the probe that measures the bandwidth of a link (0: latency only)
    #[arg(long, default_value_t = 4 * 1024 * 1024)]
    probe_bytes: u64,

    #[command(subcommand)]
    command: Option<Action>,
}

#[derive(Subcommand, Debug)]
enum Action {
    /// The interface (the default)
    Tui,
    /// Print what every server holds, once
    Status {
        /// As JSON
        #[arg(long)]
        json: bool,
    },
    /// Run one request on one server, and print its reply
    Request {
        /// The node name of the server
        node: String,
        /// The request: INFO, PEERS, CLIENTS, FILES, WAITERS, PING, PROBE, COMMIT, RELEASE,
        /// HISTORY, CONFIG (or its code)
        request: String,
        /// Its arguments
        args: Vec<String>,
    },
    /// Measure the latency and the bandwidth of every link, and print them as JSON
    Links {
        /// Round trips of each ping
        #[arg(long, default_value_t = 5)]
        rounds: u32,
    },
    /// Print the configuration that a server runs with, its secrets hidden
    Config {
        /// The node name of the server (default: the first one)
        node: Option<String>,
    },
}

/// Which servers to connect to, and what `--config` says, if it was needed.
struct Setup {
    watch: Watch,
    config: Option<CapioConfig>,
}

/// Find the servers: the ones given with `-e`, or else the one that runs on this machine, or else
/// the ones that `--config` tells of. `capio_server` is only run in the last case, or to complete
/// `-e` with the token of `--config`.
fn setup(cli: &Cli) -> Result<Setup> {
    let instances = discover::instances();
    let missing = if cli.endpoints.is_empty() {
        match discover::choose(&instances, None) {
            Ok(_) => {
                return Ok(Setup {
                    watch: Watch::Running(cli.token.clone()),
                    config: None,
                });
            }
            Err(why) => Some(why),
        }
    } else {
        None
    };
    let several = instances.iter().filter(|i| i.socket.is_some()).count() > 1;
    if let (Some(why), None, true) = (&missing, &cli.config, several) {
        bail!("{why}"); // the user says which one, before the screen changes
    }
    let config = match &cli.config {
        Some(file) => Some(
            CapioConfig::resolve(&cli.capio_server, Some(file), &cli.overrides).with_context(
                || match &missing {
                    Some(why) => format!("{why}, and {} cannot be read", file.display()),
                    None => format!("{} cannot be read", file.display()),
                },
            )?,
        ),
        None => None,
    };
    let token = cli
        .token
        .clone()
        .or_else(|| config.as_ref().and_then(CapioConfig::control_token));
    let endpoints: Vec<Endpoint> = if cli.endpoints.is_empty() {
        config
            .as_ref()
            .map(CapioConfig::endpoints)
            .unwrap_or_default()
    } else {
        cli.endpoints.iter().map(|e| Endpoint::parse(e)).collect()
    };
    let watch = if endpoints.is_empty() {
        Watch::Running(token) // there is none yet: it connects when one starts
    } else {
        let target = |endpoint| Target {
            endpoint,
            token: token.clone(),
        };
        Watch::These(endpoints.into_iter().map(target).collect())
    };
    Ok(Setup { watch, config })
}

/// A monitor of the servers in `watch`, for the commands that need them now.
fn monitor(watch: &Watch, timeout: Duration) -> Result<Monitor> {
    let targets = match watch {
        Watch::These(targets) => targets.clone(),
        Watch::Running(token) => {
            let found = discover::choose(&discover::instances(), None);
            let endpoint = found.map_err(anyhow::Error::msg)?;
            vec![Target {
                endpoint,
                token: token.clone(),
            }]
        }
    };
    Ok(Monitor::new(targets, timeout))
}

/// The configuration of `node`, or of the first server there is.
fn configuration(monitor: &mut Monitor, node: Option<&String>) -> Result<(String, Value)> {
    monitor.route();
    let node = match node {
        Some(node) => node.clone(),
        None => monitor
            .nodes()
            .into_iter()
            .next()
            .with_context(|| format!("no server answers: {}", monitor.errors().join("; ")))?,
    };
    let config = monitor.request(&node, Request::Config, "")?;
    Ok((node, config))
}

/// Where the nodes of the tailnet are listed: as `--config` says, or as a running server does.
fn headscale(cli: &Cli, setup: &Setup, timeout: Duration) -> Result<Option<HeadscaleSource>> {
    if !cli.headscale {
        return Ok(None);
    }
    let config = match &setup.config {
        Some(config) => config.clone(),
        None => {
            let mut monitor = monitor(&setup.watch, timeout)?;
            CapioConfig::from_reply(configuration(&mut monitor, None)?.1)
        }
    };
    let api_key = cli.headscale_api_key.clone();
    let api_key = api_key.or_else(|| setup.config.as_ref()?.headscale_api_key());
    let token = match &setup.watch {
        Watch::These(targets) => targets.first().and_then(|target| target.token.clone()),
        Watch::Running(token) => token.clone(),
    };
    Ok(Some(HeadscaleSource {
        url: config
            .headscale_url()
            .context("--headscale: the servers are not configured with a Headscale")?,
        api_key: api_key.context(
            "--headscale needs the API key: --headscale-api-key or CAPIO_HEADSCALE_API_KEY",
        )?,
        tag: config.headscale_tag(),
        port: config.control_tailnet_port(),
        token,
    }))
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let timeout = Duration::from_secs_f64(cli.timeout.max(0.1));
    let setup = setup(&cli)?;
    match &cli.command {
        None | Some(Action::Tui) => tui(setup, &cli, timeout),
        Some(Action::Config { node }) => {
            let (_, config) = configuration(&mut monitor(&setup.watch, timeout)?, node.as_ref())?;
            println!("{}", serde_json::to_string_pretty(&config)?);
            Ok(())
        }
        Some(Action::Status { json }) => {
            let mut monitor = monitor(&setup.watch, timeout)?;
            let snapshot = monitor.snapshot();
            if *json {
                println!("{}", serde_json::to_string_pretty(&snapshot)?);
            } else {
                print_status(&snapshot);
            }
            Ok(())
        }
        Some(Action::Request {
            node,
            request,
            args,
        }) => {
            let request =
                Request::parse(request).with_context(|| format!("unknown request {request}"))?;
            let mut monitor = monitor(&setup.watch, timeout)?;
            let data = monitor.request(node, request, &args.join(" "))?;
            println!("{}", serde_json::to_string_pretty(&data)?);
            Ok(())
        }
        Some(Action::Links { rounds }) => {
            let mut monitor = monitor(&setup.watch, timeout)?;
            monitor.snapshot();
            let links = monitor.measure(&monitor.nodes(), *rounds, cli.probe_bytes);
            println!("{}", serde_json::to_string_pretty(&links)?);
            Ok(())
        }
    }
}

fn print_status(snapshot: &monitor::Snapshot) {
    for line in &snapshot.unreachable {
        println!("unreachable {line}");
    }
    for server in &snapshot.servers {
        let info = server.info.clone().unwrap_or_default();
        println!(
            "{} {} backend={} apps={} files={} blocked={}{}",
            server.node,
            if server.info.is_some() {
                "up"
            } else if server.control_is_off() {
                "control-off"
            } else {
                "down"
            },
            info.backend,
            server.clients.len(),
            server.files.memory.len() + server.files.fs.len(),
            server.waiters.iter().filter(|w| w.kind == "waiter").count(),
            server
                .error
                .as_ref()
                .map(|e| format!(" error: {e}"))
                .unwrap_or_default()
        );
        for client in &server.clients {
            println!(
                "  app {} pid {} tid {} through {}",
                client.app,
                client.pid,
                client.tid,
                model::client_kind_label(&client.kind, &client.variant)
            );
        }
    }
}

fn tui(setup: Setup, cli: &Cli, timeout: Duration) -> Result<()> {
    let interval = Duration::from_secs_f64(cli.interval.max(0.2));
    let endpoints = match &setup.watch {
        Watch::These(targets) => targets.iter().map(|t| t.endpoint.to_string()).collect(),
        Watch::Running(_) => vec!["to the server that runs on this machine".to_string()],
    };
    let headscale = headscale(cli, &setup, timeout)?;
    let ask_where = matches!(setup.watch, Watch::Running(_)) && setup.config.is_none();
    let (sender, updates) = mpsc::channel();
    let poller = Poller::start(setup.watch, headscale, interval, timeout, sender);

    let mut terminal = ratatui::init();
    // the hook of ratatui gives the terminal back after a panic, but not the mouse
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = execute!(std::io::stdout(), DisableMouseCapture);
        hook(info);
    }));
    let _ = execute!(std::io::stdout(), EnableMouseCapture);
    let mut app = App::new(endpoints, interval, cli.probe_bytes);
    app.ask_where = ask_where;
    let result = interact(&mut terminal, &mut app, &poller, &updates);
    let _ = execute!(std::io::stdout(), DisableMouseCapture);
    ratatui::restore();
    result
}

/// Draw, and handle the updates, the keys and the mouse, until the user quits.
fn interact(
    terminal: &mut DefaultTerminal,
    app: &mut App,
    poller: &Poller,
    updates: &Receiver<Update>,
) -> Result<()> {
    // the ages of what is shown grow, and what is going on turns
    let redraw = |app: &App| Duration::from_millis(if app.is_busy() { 100 } else { 500 });
    let mut drawn: Option<Instant> = None;
    while !app.quit {
        let mut changed = drawn.is_none_or(|at| at.elapsed() >= redraw(app));
        while let Ok(update) = updates.try_recv() {
            if let Some(command) = app.update(update) {
                poller.send(command);
            }
            changed = true;
        }
        // every event there is before drawing once: a wheel sends many
        while event::poll(Duration::ZERO)? {
            match event::read()? {
                Event::Key(key) if key.kind != KeyEventKind::Release => {
                    if let Some(command) = app.key(key) {
                        poller.send(command);
                    }
                }
                Event::Mouse(mouse) => app.mouse(mouse),
                _ => {}
            }
            changed = true;
        }
        if changed {
            terminal.draw(|frame| ui::draw(frame, app))?;
            drawn = Some(Instant::now());
        }
        // once it is drawn, the window knows which bytes it shows
        if let Some(command) = app.missing_content() {
            poller.send(command);
        }
        event::poll(Duration::from_millis(50))?;
    }
    Ok(())
}
