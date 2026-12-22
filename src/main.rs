//! capio-monitor: watch and steer the CAPIO servers of a workflow, from a terminal.

mod app;
mod config;
mod console;
mod format;
mod headscale;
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

use crate::app::App;
use crate::config::CapioConfig;
use crate::monitor::{Monitor, Target};
use crate::poller::{HeadscaleSource, Poller, Update};
use crate::protocol::{Endpoint, Request};

#[derive(Parser, Debug)]
#[command(version, about = "Watch and steer the CAPIO servers of a workflow")]
struct Cli {
    /// The capio.yaml of the workflow: the monitor reads the control service, its token and the
    /// Headscale settings from it, as capio_server resolves it
    #[arg(short, long)]
    config: Option<PathBuf>,

    /// The capio_server that resolves --config (with --print-config-json)
    #[arg(long, default_value = "capio_server")]
    capio_server: String,

    /// Override a setting of --config, as capio_server -o does
    #[arg(short = 'o', long = "set", value_name = "KEY=VALUE")]
    overrides: Vec<String>,

    /// Where a server listens: unix:/path, /path or host:port. May be repeated
    #[arg(short, long = "endpoint")]
    endpoints: Vec<String>,

    /// The token of the control service (default: from --config)
    #[arg(short, long, env = "CAPIO_CONTROL_TOKEN", hide_env_values = true)]
    token: Option<String>,

    /// Reach every server inside the tailnet, from the node list of Headscale (needs its API
    /// key and capio.control.tailnet_port)
    #[arg(long)]
    headscale: bool,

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
    /// Print where the monitor connects, from --config and the options
    Config,
}

/// Where to connect, and how to find the servers in the tailnet.
struct Setup {
    targets: Vec<Target>,
    headscale: Option<HeadscaleSource>,
    config: Option<CapioConfig>,
}

fn setup(cli: &Cli) -> Result<Setup> {
    let config = match &cli.config {
        Some(file) => Some(CapioConfig::resolve(
            &cli.capio_server,
            Some(file),
            &cli.overrides,
        )?),
        None => None,
    };
    let token = cli
        .token
        .clone()
        .or_else(|| config.as_ref().and_then(CapioConfig::control_token));
    let mut endpoints: Vec<Endpoint> = cli.endpoints.iter().map(|e| Endpoint::parse(e)).collect();
    if let (Some(config), Some(file)) = (&config, &cli.config) {
        if !config.control_enabled() {
            eprintln!(
                "warning: capio.control.enabled is false in {}: the servers do not listen",
                file.display()
            );
        }
        if endpoints.is_empty() {
            endpoints = config.endpoints();
        }
        if endpoints.is_empty() && !cli.headscale {
            endpoints.push(Endpoint::Unix(config.control_socket()));
        }
    }
    if endpoints.is_empty() && !cli.headscale {
        // the socket of the default workflow
        endpoints.push(Endpoint::Unix(CapioConfig::default().control_socket()));
    }
    let headscale = match (&config, cli.headscale) {
        (Some(config), true) => {
            let url = config
                .headscale_url()
                .context("--headscale: no Headscale URL in the configuration")?;
            let api_key = config.headscale_api_key().context(
                "--headscale: the monitor lists the nodes with the API key of Headscale \
                 (capio.discovery.config.headscale.api_key)",
            )?;
            Some(HeadscaleSource {
                url,
                api_key,
                tag: config.headscale_tag(),
                port: config.control_tailnet_port(),
                token: token.clone(),
            })
        }
        (None, true) => bail!("--headscale needs --config"),
        _ => None,
    };
    Ok(Setup {
        targets: endpoints
            .into_iter()
            .map(|endpoint| Target {
                endpoint,
                token: token.clone(),
            })
            .collect(),
        headscale,
        config,
    })
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let setup = setup(&cli)?;
    let timeout = Duration::from_secs_f64(cli.timeout.max(0.1));
    match &cli.command {
        None | Some(Action::Tui) => tui(setup, &cli, timeout),
        Some(Action::Config) => {
            for target in &setup.targets {
                println!(
                    "{}{}",
                    target.endpoint,
                    if target.token.is_some() {
                        " (token)"
                    } else {
                        ""
                    }
                );
            }
            if let Some(headscale) = &setup.headscale {
                println!(
                    "headscale {} tag {} port {}",
                    headscale.url, headscale.tag, headscale.port
                );
            }
            if let Some(config) = &setup.config {
                println!(
                    "workflow {} backend {}",
                    config.workflow_name(),
                    config.backend()
                );
                for (key, value) in config.values() {
                    let secret = key.ends_with("token") || key.ends_with("_key");
                    if secret && value.as_str().is_some_and(|v| !v.is_empty()) {
                        println!("  {key} = <hidden>");
                    } else {
                        println!("  {key} = {value}");
                    }
                }
            }
            Ok(())
        }
        Some(Action::Status { json }) => {
            let mut monitor = Monitor::new(setup.targets, timeout);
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
            let mut monitor = Monitor::new(setup.targets, timeout);
            let data = monitor.request(node, request, &args.join(" "))?;
            println!("{}", serde_json::to_string_pretty(&data)?);
            Ok(())
        }
        Some(Action::Links { rounds }) => {
            let mut monitor = Monitor::new(setup.targets, timeout);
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
            if server.info.is_some() { "up" } else { "down" },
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
    let endpoints = setup
        .targets
        .iter()
        .map(|target| target.endpoint.to_string())
        .collect();
    let (sender, updates) = mpsc::channel();
    let poller = Poller::start(setup.targets, setup.headscale, interval, timeout, sender);

    let mut terminal = ratatui::init();
    // the hook of ratatui gives the terminal back after a panic, but not the mouse
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = execute!(std::io::stdout(), DisableMouseCapture);
        hook(info);
    }));
    let _ = execute!(std::io::stdout(), EnableMouseCapture);
    let mut app = App::new(endpoints, interval, cli.probe_bytes);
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
    const REDRAW: Duration = Duration::from_millis(500); // the ages of what is shown grow
    let mut drawn: Option<Instant> = None;
    while !app.quit {
        let mut changed = drawn.is_none_or(|at| at.elapsed() >= REDRAW);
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
        event::poll(Duration::from_millis(50))?;
    }
    Ok(())
}
