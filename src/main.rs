//! capio-tools: describe a workflow for CAPIO, configure its servers, and watch and steer them, in
//! a window.

mod announcements;
mod causes;
mod config;
mod configuration;
mod content;
mod discover;
mod files;
mod format;
mod headscale;
mod manual;
mod model;
mod monitor;
mod native;
mod paths;
mod poller;
mod protocol;
mod refresher;
mod state;
mod tailnet;
mod view;
mod web;
#[cfg_attr(not(feature = "window"), path = "no_window.rs")]
mod window;

use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use serde_json::Value;

use crate::config::{CapioConfig, Place};
use crate::headscale::Headscale;
use crate::monitor::Monitor;
use crate::poller::{HeadscaleSource, Poller, Search, Watch};
use crate::protocol::{Endpoint, Request};
use crate::state::State;
use crate::web::{Dashboard, Facts, Tailnet};

/// How long a command waits for the servers of a tailnet at least: a node that has just joined often
/// loses its first packets, and WireGuard sends them again after some seconds.
const FIRST_CONTACT: Duration = Duration::from_secs(25);

#[derive(Parser, Debug)]
#[command(
    version,
    about = "Describe a workflow for CAPIO, configure its servers, and watch and steer them"
)]
struct Cli {
    /// The capio.yaml of the workflow: it tells how to find the servers, in their tailnet or with
    /// MTCL, and their token (default: the settings of the server that runs on this machine)
    #[arg(short, long)]
    config: Option<PathBuf>,

    /// Override a setting of --config, as capio_server -o does; or give it, with no --config
    #[arg(short = 'o', long = "set", value_name = "KEY=VALUE")]
    overrides: Vec<String>,

    /// The host:port where the MTCL backend of a server listens, for the servers that cannot be found
    /// because their announcements do not get here. May be repeated
    #[arg(short, long = "endpoint")]
    endpoints: Vec<String>,

    /// The token of the control service, if the servers have one (default: from --config)
    #[arg(short, long, env = "CAPIO_CONTROL_TOKEN", hide_env_values = true)]
    token: Option<String>,

    /// Also list the machines and the join keys of the tailnet. Needs the API key of Headscale;
    /// the rest comes from --config, or from a server
    #[arg(long)]
    headscale: bool,

    /// Let the window change the tailnet: its machines, their routes and its join keys
    #[arg(long, requires = "headscale")]
    headscale_manage: bool,

    /// The API key of Headscale, for --headscale
    #[arg(long, env = "CAPIO_HEADSCALE_API_KEY", hide_env_values = true)]
    headscale_api_key: Option<String>,

    /// Seconds between two refreshes; servers that reply slowly are refreshed less often
    #[arg(short, long, default_value_t = 2.0)]
    interval: f64,

    /// Seconds a request waits for its reply
    #[arg(long, default_value_t = 10.0)]
    timeout: f64,

    /// Bytes of the probe that measures the bandwidth of a link (0: latency only)
    #[arg(long, default_value_t = 4 * 1024 * 1024)]
    probe_bytes: u64,

    /// Seconds between the measures of the round trips that start by themselves in the window
    /// (0: only measure when asked)
    #[arg(long, default_value_t = 30.0, value_name = "SECS")]
    ping_interval: f64,

    /// Without a command, the window opens
    #[command(subcommand)]
    command: Option<Action>,
}

#[derive(Subcommand, Debug)]
enum Action {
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
        /// HISTORY, CONFIG, READ (or its code)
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
    /// Print the configuration that the options give, for the monitor itself
    #[command(name = discover::RESOLVE, hide = true)]
    Resolve,
}

/// Which servers to connect to, and what `--config` says, if it was needed.
struct Setup {
    watch: Watch,
    config: Option<CapioConfig>,
}

/// Find where the servers are: at the addresses given with `-e`, or else where the configuration
/// says, or else where the servers that run on this machine do.
fn setup(cli: &Cli) -> Result<Setup> {
    let config = if cli.config.is_some() || !cli.overrides.is_empty() {
        Some(resolve(cli).context("the configuration cannot be read")?)
    } else {
        None
    };
    let watch = if !cli.endpoints.is_empty() {
        let endpoints = cli.endpoints.iter().map(|e| Endpoint::parse(e));
        let given = config.as_ref().and_then(CapioConfig::control_token);
        Watch::these(
            endpoints.collect::<Result<_>>()?,
            cli.token.clone().or(given),
        )
    } else if let Some(config) = &config {
        let place = config.place().context("the configuration")?;
        Watch::In(match &cli.config {
            Some(file) => place.beside(file),
            None => place,
        })
    } else {
        Watch::Here(cli.token.clone())
    };
    Ok(Setup { watch, config })
}

/// The configuration that the options give.
fn resolve(cli: &Cli) -> Result<CapioConfig> {
    let mut overrides = cli.overrides.clone();
    overrides.extend(cli.token.iter().map(|t| format!("capio.control.token={t}")));
    CapioConfig::resolve(cli.config.as_deref(), &overrides)
}

/// A monitor of the servers in `watch`, for the commands that need them now.
fn monitor(watch: &Watch, timeout: Duration) -> Result<Monitor> {
    let mut timeout = timeout;
    let mut search = Search::default();
    let targets = match (watch, search.place(watch)?) {
        (Watch::These(given), _) => given.clone(),
        (_, Some(place)) => {
            if let Place::Tailnet(settings) = &place {
                tailnet::join(settings)?;
                timeout = timeout.max(FIRST_CONTACT);
            }
            let found = search.servers(&place)?;
            if found.is_empty() {
                bail!("no other machine is online in {place}");
            }
            found
        }
        _ => Vec::new(),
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
    let url = config
        .headscale_url()
        .context("--headscale: the servers have no capio.backend.config.tailnet.control_url")?;
    let api_key = cli
        .headscale_api_key
        .as_ref()
        .context("--headscale needs the API key: --headscale-api-key or CAPIO_HEADSCALE_API_KEY")?;
    Ok(Some(HeadscaleSource {
        api: Headscale::new(&url, api_key),
        tag: config.headscale_tag(),
    }))
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let timeout = Duration::from_secs_f64(cli.timeout.max(0.1));
    if let Some(Action::Resolve) = &cli.command {
        // not cli.token: that comes from the variables, which the file goes before
        let config = CapioConfig::resolve(cli.config.as_deref(), &cli.overrides)?;
        println!("{}", serde_json::to_string(config.values())?);
        return Ok(());
    }
    let setup = setup(&cli)?;
    let result = run(&cli, setup, timeout);
    tailnet::leave();
    result
}

fn run(cli: &Cli, setup: Setup, timeout: Duration) -> Result<()> {
    match &cli.command {
        None | Some(Action::Resolve) => show(setup, cli, timeout),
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

/// Show the window until the user closes it.
fn show(setup: Setup, cli: &Cli, timeout: Duration) -> Result<()> {
    let windows = window::Windows::new()?;
    let interval = Duration::from_secs_f64(cli.interval.max(0.2));
    let ping_every = Some(cli.ping_interval).filter(|seconds| *seconds > 0.0);
    let ping_every = ping_every.map(|seconds| Duration::from_secs_f64(seconds.max(1.0)));
    let headscale = headscale(cli, &setup, timeout)?;
    let facts = Facts {
        interval: interval.as_secs_f64(),
        probe_bytes: cli.probe_bytes,
        endpoints: match &setup.watch {
            Watch::These(given) => given.iter().map(|t| t.endpoint.to_string()).collect(),
            _ => Vec::new(),
        },
        tailnet: headscale.as_ref().map(|source| Tailnet {
            api: source.api.clone(),
            tag: source.tag.clone(),
            manages: cli.headscale_manage,
        }),
    };
    let (sender, updates) = mpsc::channel();
    let poller = Poller::start(setup.watch, headscale, interval, timeout, sender);
    let state = State::new(ping_every, cli.probe_bytes);
    let dashboard = Dashboard::start(facts, poller, state, updates);
    windows.run(web::router(dashboard))
}
