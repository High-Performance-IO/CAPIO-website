//! The node of this process in the tailnet of the servers, made by CAPIO's own code (`native/`): it
//! needs no root, no Tailscale on the machine, and no server here.
//!
//! A process has one node. It is asked for with `join`, which waits, or with `keep_joined`, which
//! does not.

use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use serde::Serialize;

use crate::native;

/// How long after a failure the tailnet is joined again.
const JOIN_AGAIN: Duration = Duration::from_secs(15);

/// A tailnet, and how the servers are reached there.
#[derive(Clone, PartialEq)]
pub struct Settings {
    /// The URL of Headscale.
    pub control_url: String,
    /// The key to join with. Without one, the user adds the node at an address.
    pub auth_key: String,
    /// The tag of the machines of the servers; empty if they have none.
    pub tag: String,
    /// The port of the control service of the servers, and their token.
    pub port: u16,
    pub token: Option<String>,
}

impl std::fmt::Debug for Settings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Settings")
            .field("control_url", &self.control_url)
            .field("tag", &self.tag)
            .field("port", &self.port)
            .finish_non_exhaustive()
    }
}

impl Settings {
    /// Whether a node made with `other` is also the one for these settings.
    fn same_node(&self, other: &Settings) -> bool {
        self.control_url == other.control_url && self.auth_key == other.auth_key
    }
}

/// How far the node is.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Progress {
    Joining,
    /// The user has to open `url` to add the node.
    Login {
        url: String,
    },
    /// It is in the tailnet with this name.
    Joined {
        name: String,
    },
    Failed {
        error: String,
    },
}

/// The node that was asked for last.
struct Node {
    settings: Settings,
    progress: Progress,
    since: Instant,
}

static NODE: Mutex<Option<Node>> = Mutex::new(None);
/// Held while a node joins: they do it one at a time.
static JOINING: Mutex<()> = Mutex::new(());

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn tell(progress: Progress) {
    if let Some(node) = lock(&NODE).as_mut() {
        node.progress = progress;
        node.since = Instant::now();
    }
}

/// Called by the node, from a thread of its own.
fn show_login_url(url: &str) {
    eprintln!("Open this address to add the monitor to the tailnet:\n\n  {url}\n");
    tell(Progress::Login { url: url.into() });
}

/// Where the nodes of this user keep their identities.
fn state_directory() -> Result<PathBuf> {
    let set = |name| std::env::var_os(name).filter(|value| !value.is_empty());
    let state = set("XDG_STATE_HOME").map(PathBuf::from);
    let state = state.or_else(|| Some(PathBuf::from(set("HOME")?).join(".local/state")));
    let state = state.context("set HOME or XDG_STATE_HOME: the node keeps its identity there")?;
    Ok(state.join("capio-tools/tailnet"))
}

/// Join the tailnet of `settings`, unless this process is in it, and wait until it is done.
pub fn join(settings: &Settings) -> Result<()> {
    begin(settings);
    finish(settings)
}

/// Record that the tailnet of `settings` is to be joined: false if there is nothing to do, or not yet.
fn begin(settings: &Settings) -> bool {
    let mut node = lock(&NODE);
    if let Some(node) = node.as_ref()
        && node.settings.same_node(settings)
    {
        let failed = matches!(node.progress, Progress::Failed { .. });
        if !failed || node.since.elapsed() < JOIN_AGAIN {
            return false;
        }
    }
    *node = Some(Node {
        settings: settings.clone(),
        progress: Progress::Joining,
        since: Instant::now(),
    });
    true
}

/// The name of this machine, without its domain, which macOS adds.
fn hostname() -> String {
    let read = std::fs::read_to_string("/proc/sys/kernel/hostname")
        .ok()
        .or_else(|| {
            let output = std::process::Command::new("hostname").output().ok()?;
            String::from_utf8(output.stdout).ok()
        });
    let name = read.unwrap_or_default();
    name.trim()
        .split('.')
        .next()
        .unwrap_or_default()
        .to_string()
}

fn finish(settings: &Settings) -> Result<()> {
    let _one = lock(&JOINING);
    let wanted = |node: &Node| node.settings.same_node(settings);
    match lock(&NODE).as_ref() {
        Some(node) if !wanted(node) => return Ok(()), // another was asked for meanwhile
        Some(node) if matches!(node.progress, Progress::Joined { .. }) => return Ok(()),
        _ => {}
    }
    let host = hostname();
    let joined = state_directory().and_then(|state| {
        let (url, key) = (&settings.control_url, &settings.auth_key);
        native::join(url, key, host.trim(), &state, show_login_url)
    });
    if !lock(&NODE).as_ref().is_some_and(wanted) {
        return Ok(());
    }
    match joined {
        Ok(name) => {
            tell(Progress::Joined { name });
            Ok(())
        }
        Err(error) => {
            tell(Progress::Failed {
                error: format!("{error:#}"),
            });
            Err(error)
        }
    }
}

/// Join the tailnet of `settings` in the background, unless this process is in it, and again after
/// a failure: how far it is. `done` is called when the state changed for good.
pub fn keep_joined(settings: &Settings, done: impl FnOnce() + Send + 'static) -> Progress {
    if begin(settings) {
        let settings = settings.clone();
        thread::spawn(move || {
            let _ = finish(&settings); // the progress tells it
            done();
        });
    }
    let node = lock(&NODE);
    node.as_ref()
        .map_or(Progress::Joining, |node| node.progress.clone())
}

/// The names of the machines with `tag` that are online.
pub fn servers(tag: &str) -> Result<Vec<String>> {
    let machines = native::tailnet_servers(tag)?;
    let online = machines.into_iter().filter(|machine| machine.online);
    Ok(online.map(|machine| machine.name).collect())
}

/// Leave the tailnet, if this process is in one, so that Headscale forgets a node with a key at once.
pub fn leave() {
    if lock(&NODE).take().is_some() {
        native::leave();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_node_that_fails_tells_why_and_is_not_made_again_at_once() {
        let settings = Settings {
            control_url: "it cannot have\0a NUL".into(),
            auth_key: "secret-key".into(),
            tag: String::new(),
            port: 1,
            token: None,
        };
        assert!(!format!("{settings:?}").contains("secret-key"));
        let error = join(&settings).unwrap_err().to_string();
        assert!(!error.contains("secret-key"), "{error}");
        let progress = keep_joined(&settings, || panic!("it is too early"));
        assert_eq!(progress, Progress::Failed { error });
        assert!(servers("").is_err());
        leave();
    }
}
