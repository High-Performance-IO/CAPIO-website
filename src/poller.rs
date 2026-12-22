//! The thread that asks the servers, so that the interface never waits for them.

use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use crate::headscale::{self, HeadscaleNode};
use crate::monitor::{Link, Monitor, Snapshot, Target};
use crate::protocol::Request;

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

/// What the interface asks the poller.
#[derive(Clone, Debug)]
pub enum Command {
    /// Refresh now.
    Refresh,
    /// Measure every link: `rounds` pings and a probe of `bytes`.
    Measure { rounds: u32, bytes: u64 },
    /// Run a request on a server.
    Run {
        node: String,
        request: Request,
        args: String,
    },
    /// Stop.
    Quit,
}

/// What the poller tells the interface.
#[derive(Clone, Debug)]
pub enum Update {
    Snapshot(Box<Snapshot>),
    Links(Vec<Link>),
    /// The reply to a Run: what was asked, and the JSON or the error.
    Reply {
        title: String,
        text: String,
        ok: bool,
    },
    /// A line for the status bar.
    Status(String),
}

/// Ask the servers every `interval`, and run the commands of the interface, until Quit.
pub fn run(
    targets: Vec<Target>,
    headscale: Option<HeadscaleSource>,
    interval: Duration,
    timeout: Duration,
    commands: Receiver<Command>,
    updates: Sender<Update>,
) {
    let mut monitor = Monitor::new(targets, timeout);
    let mut next = Instant::now();
    loop {
        let wait = next.saturating_duration_since(Instant::now());
        let command = match commands.recv_timeout(wait) {
            Ok(command) => Some(command),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        match command {
            Some(Command::Quit) => return,
            Some(Command::Measure { rounds, bytes }) => {
                let _ = updates.send(Update::Status(format!(
                    "measuring the links between {} servers...",
                    monitor.nodes().len()
                )));
                let links = monitor.measure(&monitor.nodes(), rounds, bytes);
                let _ = updates.send(Update::Status(format!("{} links measured", links.len())));
                if updates.send(Update::Links(links)).is_err() {
                    return;
                }
            }
            Some(Command::Run {
                node,
                request,
                args,
            }) => {
                let title = format!("{} {} {}", node, request.name(), args);
                let update = match monitor.request(&node, request, &args) {
                    Ok(data) => Update::Reply {
                        title,
                        text: serde_json::to_string_pretty(&data).unwrap_or_default(),
                        ok: true,
                    },
                    Err(error) => Update::Reply {
                        title,
                        text: format!("{error:#}"),
                        ok: false,
                    },
                };
                if updates.send(update).is_err() {
                    return;
                }
                next = Instant::now(); // show what the command changed
            }
            Some(Command::Refresh) | None => {
                let nodes = read_headscale(&headscale, &mut monitor, &updates);
                let mut snapshot = monitor.snapshot();
                snapshot.headscale = nodes;
                if updates.send(Update::Snapshot(Box::new(snapshot))).is_err() {
                    return;
                }
                next = Instant::now() + interval;
            }
        }
    }
}

/// Read the nodes of Headscale, and add the endpoints of the servers in the tailnet.
fn read_headscale(
    source: &Option<HeadscaleSource>,
    monitor: &mut Monitor,
    updates: &Sender<Update>,
) -> Vec<HeadscaleNode> {
    let Some(source) = source else {
        return Vec::new();
    };
    match headscale::list_nodes(&source.url, &source.api_key, &source.tag) {
        Ok(nodes) => {
            if source.port != 0 {
                monitor.add_targets(
                    nodes
                        .iter()
                        .filter(|node| node.online)
                        .filter_map(|node| node.endpoint(source.port))
                        .map(|endpoint| Target {
                            endpoint,
                            token: source.token.clone(),
                        })
                        .collect(),
                );
            }
            nodes
        }
        Err(error) => {
            let _ = updates.send(Update::Status(format!("Headscale: {error:#}")));
            Vec::new()
        }
    }
}
