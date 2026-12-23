//! capio-tools: describe a workflow for CAPIO, configure its servers, and watch and steer them, in
//! a web page.

mod causes;
mod config;
mod content;
mod discover;
mod files;
mod format;
mod guard;
mod headscale;
mod launch;
mod manual;
mod model;
mod monitor;
mod native;
mod paths;
mod poller;
mod protocol;
mod refresher;
mod state;
mod view;
mod web;

use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use serde_json::Value;
use tokio::net::TcpListener;

use crate::config::CapioConfig;
use crate::guard::Guard;
use crate::headscale::Headscale;
use crate::monitor::{Monitor, Target};
use crate::poller::{HeadscaleSource, Poller, Watch};
use crate::protocol::{Endpoint, Request};
use crate::state::State;
use crate::web::{Dashboard, Facts, Tailnet};

/// Where the dashboard listens when the command line does not say.
const DEFAULT_ADDRESS: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 7780);
/// How many ports after the default one are tried when it is taken.
const MORE_PORTS: u16 = 20;

#[derive(Parser, Debug)]
#[command(
    version,
    about = "Describe a workflow for CAPIO, configure its servers, and watch and steer them"
)]
struct Cli {
    /// The capio.yaml of the workflow, for when no server runs on this machine: it tells where
    /// the servers listen and their token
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

    /// Let the dashboard change the tailnet: its machines, their routes and its join keys. Only
    /// while the dashboard listens on this machine alone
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

    #[command(flatten)]
    page: Page,

    #[command(subcommand)]
    command: Option<Action>,
}

/// The options of the dashboard.
#[derive(clap::Args, Debug)]
struct Page {
    /// Where the dashboard listens (default: 127.0.0.1:7780, or the next port that is free). On
    /// another address than this machine's own, anyone who has the link can use the dashboard
    #[arg(short, long, value_name = "ADDRESS:PORT")]
    listen: Option<SocketAddr>,

    /// The token that the dashboard asks for, at least 16 characters (default: a new one each time)
    #[arg(long, env = "CAPIO_TOOLS_ACCESS_TOKEN", hide_env_values = true)]
    access_token: Option<String>,

    /// Another host name that the dashboard is reached by. May be repeated
    #[arg(long = "allow-host", value_name = "NAME")]
    allowed_hosts: Vec<String>,

    /// Seconds between the measures of the round trips that start by themselves while a page is
    /// open (0: only measure when asked)
    #[arg(long, default_value_t = 30.0, value_name = "SECS")]
    ping_interval: f64,
}

#[derive(Subcommand, Debug)]
enum Action {
    /// The dashboard (the default)
    #[command(alias = "tui")]
    Serve,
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
    let serves = matches!(cli.command, None | Some(Action::Serve));
    if let (Some(why), None, true, false) = (&missing, &cli.config, several, serves) {
        bail!("{why}"); // the dashboard asks which one instead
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
    let token = match &setup.watch {
        Watch::These(targets) => targets.first().and_then(|target| target.token.clone()),
        Watch::Running(token) => token.clone(),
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
        port: config.control_tailnet_port(),
        token,
    }))
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let timeout = Duration::from_secs_f64(cli.timeout.max(0.1));
    let setup = setup(&cli)?;
    match &cli.command {
        None | Some(Action::Serve) => serve(setup, &cli, timeout),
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

/// Run the dashboard until the user ends it.
fn serve(setup: Setup, cli: &Cli, timeout: Duration) -> Result<()> {
    let interval = Duration::from_secs_f64(cli.interval.max(0.2));
    let endpoints = match &setup.watch {
        Watch::These(targets) => targets.iter().map(|t| t.endpoint.to_string()).collect(),
        Watch::Running(_) => Vec::new(),
    };
    let token = match &cli.page.access_token {
        Some(token) if token.len() < guard::SHORTEST_TOKEN => bail!(
            "the access token is too short: give at least {} characters",
            guard::SHORTEST_TOKEN
        ),
        Some(token)
            if !token
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.~".contains(&b)) =>
        {
            bail!("the access token may only have letters, digits and - _ . ~")
        }
        Some(token) => token.clone(),
        None => guard::new_token()?,
    };
    let ping_every = Some(cli.page.ping_interval).filter(|seconds| *seconds > 0.0);
    let ping_every = ping_every.map(|seconds| Duration::from_secs_f64(seconds.max(1.0)));
    let headscale = headscale(cli, &setup, timeout)?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    runtime.block_on(async {
        let listener = listen(cli.page.listen).await?;
        let address = listener.local_addr()?;
        let local = address.ip().is_loopback();
        let facts = Facts {
            interval: interval.as_secs_f64(),
            probe_bytes: cli.probe_bytes,
            endpoints,
            manages: local,
            tailnet: headscale.as_ref().map(|source| Tailnet {
                api: source.api.clone(),
                tag: source.tag.clone(),
                manages: local && cli.headscale_manage,
            }),
        };
        let (sender, updates) = mpsc::channel();
        let poller = Poller::start(setup.watch, headscale, interval, timeout, sender);
        let guard = Guard::new(token.clone(), cli.page.allowed_hosts.clone());
        let state = State::new(ping_every, cli.probe_bytes);
        let dashboard = Dashboard::start(guard, facts, poller, state, updates);
        let shown = SocketAddr::new(reachable(address.ip()), address.port());
        println!("The dashboard is at\n\n  http://{shown}/#token={token}\n");
        if !local {
            println!(
                "It listens on the network, and what it sends is not encrypted. Anyone who has this\n\
                 link can release apps and read files. An SSH tunnel to a local address is safer.\n"
            );
        }
        if !local && cli.headscale_manage {
            println!("--headscale-manage has no effect on the network: the tailnet is read-only.\n");
        }
        println!("Press Ctrl-C to end it. The servers go on.");
        axum::serve(listener, web::router(dashboard)).await?;
        Ok(())
    })
}

/// An address that others reach this machine at, when it listens on all of them.
fn reachable(address: IpAddr) -> IpAddr {
    if !address.is_unspecified() {
        return address;
    }
    // no packet is sent: this only asks the system which address it would use
    let any = if address.is_ipv4() {
        "0.0.0.0:0"
    } else {
        "[::]:0"
    };
    let far = if address.is_ipv4() {
        "192.0.2.1:9"
    } else {
        "[2001:db8::1]:9"
    };
    let own = UdpSocket::bind(any).and_then(|socket| {
        socket.connect(far)?;
        socket.local_addr()
    });
    own.map_or(address, |own| own.ip())
}

/// Listen on `address`; without one, on the default address or the next port that is free.
async fn listen(address: Option<SocketAddr>) -> Result<TcpListener> {
    if let Some(address) = address {
        let listener = TcpListener::bind(address).await;
        return listener.with_context(|| format!("cannot listen on {address}"));
    }
    let mut address = DEFAULT_ADDRESS;
    loop {
        match TcpListener::bind(address).await {
            Ok(listener) => return Ok(listener),
            Err(error)
                if error.kind() == std::io::ErrorKind::AddrInUse
                    && address.port() < DEFAULT_ADDRESS.port() + MORE_PORTS =>
            {
                address.set_port(address.port() + 1);
            }
            Err(error) => {
                return Err(error).with_context(|| format!("cannot listen on {address}"));
            }
        }
    }
}
