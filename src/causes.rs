//! Why an app waits: who holds the file it waits for, who writes it, and what holds that app up.

use std::collections::BTreeSet;

use serde::Serialize;

use crate::model::Waiter;
use crate::monitor::{ServerSnapshot, Snapshot};

/// An app that writes a file that another one waits for.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Producer {
    pub node: String,
    pub app: String,
    pub tid: i64,
    /// The file that this app waits for itself, if it is blocked.
    pub waits_for: Option<String>,
}

/// What the wait of an app depends on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// The app that writes the file is running: the wait should end by itself.
    Running,
    /// No connected app is known to write the file, or the one that the chain leads to.
    NoProducer,
    /// The apps wait for each other.
    Deadlock,
    /// The server does not tell which file the wait is for.
    #[default]
    Unknown,
}

/// Why an app waits.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Cause {
    pub verdict: Verdict,
    /// The app that writes the file, then the one that it waits for in turn, and so on.
    pub chain: Vec<Producer>,
}

/// The apps that wait on `server`. A thread that works, or that was released, does not count.
pub fn waiting(server: &ServerSnapshot) -> impl Iterator<Item = &Waiter> {
    let waits = |waiter: &&Waiter| waiter.kind == "waiter" && !waiter.released;
    server.waiters.iter().filter(waits)
}

/// The path that the app `tid` of `node` waits for, if it is blocked.
fn awaited(snapshot: &Snapshot, node: &str, tid: i64) -> Option<String> {
    let waiter = waiting(snapshot.server(node)?).find(|waiter| waiter.client == tid)?;
    waiter.path().map(str::to_string)
}

/// The app that writes `path`. When several do, one that is running comes before one that waits.
fn producer(snapshot: &Snapshot, path: &str) -> Option<Producer> {
    let mut found: Option<Producer> = None;
    for server in &snapshot.servers {
        for client in &server.clients {
            if client.produced.iter().any(|produced| produced == path) {
                let producer = Producer {
                    node: server.node.clone(),
                    app: client.app.clone(),
                    tid: client.tid,
                    waits_for: awaited(snapshot, &server.node, client.tid),
                };
                if producer.waits_for.is_none() {
                    return Some(producer);
                }
                found.get_or_insert(producer);
            }
        }
    }
    found
}

/// Why `waiter` of the server `node` waits.
pub fn cause(snapshot: &Snapshot, node: &str, waiter: &Waiter) -> Cause {
    let Some(path) = waiter.path() else {
        return Cause::default();
    };
    let mut path = path.to_string();
    let mut seen = BTreeSet::from([(node.to_string(), waiter.client)]);
    let mut chain = Vec::new();
    let verdict = loop {
        let Some(producer) = producer(snapshot, &path) else {
            break Verdict::NoProducer;
        };
        let known = !seen.insert((producer.node.clone(), producer.tid));
        let next = producer.waits_for.clone();
        chain.push(producer);
        match next {
            _ if known => break Verdict::Deadlock,
            None => break Verdict::Running,
            Some(next) => path = next,
        }
    };
    Cause { verdict, chain }
}

/// The app of a waiter, with its thread.
pub fn who(waiter: &Waiter) -> String {
    match (&waiter.app, waiter.client) {
        (Some(app), client) => format!("{app} ({client})"),
        (None, client) if client >= 0 => format!("thread {client}"),
        _ => "another server".into(),
    }
}

/// What the app sees when `waiter` is released.
pub fn release_effect(waiter: &Waiter) -> &'static str {
    match waiter.request() {
        "open" => "its open fails, because there is no such file (ENOENT)",
        "stat" => "its stat fails, because there is no such file (ENOENT)",
        "read" => "its read ends as it does at the end of the file",
        "clone" => "the new thread goes on",
        _ => "the server answers as if there were nothing to wait for",
    }
}

/// What a waiter waits for, for people: "to be created" rather than "its creation".
pub fn reason(waiter: &Waiter) -> &str {
    match waiter.waits_for() {
        "its creation" => "to be created",
        "its commit" => "to be committed",
        "its data" => "to have more data",
        "its entries" => "to have entries",
        "its consent" => "to have its consent",
        other => other,
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::model::{ClientEntry, Files, Info, MemoryFile};

    pub fn client(tid: i64, app: &str, produced: &[&str]) -> ClientEntry {
        ClientEntry {
            tid,
            pid: tid,
            app: app.into(),
            variant: "memory".into(),
            kind: "pycapio".into(),
            produced: produced.iter().map(|p| p.to_string()).collect(),
        }
    }

    pub fn waiter(id: u64, tid: i64, app: &str, path: &str) -> Waiter {
        Waiter {
            id,
            kind: "waiter".into(),
            name: format!("read of {path} by {tid}: its commit"),
            seconds: 100.0 - id as f64,
            client: tid,
            app: Some(app.into()),
            releasable: true,
            released: false,
        }
    }

    pub fn server(
        node: &str,
        clients: Vec<ClientEntry>,
        waiters: Vec<Waiter>,
        path: &str,
    ) -> ServerSnapshot {
        ServerSnapshot {
            node: node.into(),
            info: Some(Info::default()),
            clients,
            waiters,
            files: Files {
                memory: vec![MemoryFile {
                    path: path.into(),
                    home: node.into(),
                    ..Default::default()
                }],
                ..Default::default()
            },
            lists_taken: Some(std::time::SystemTime::now()),
            ..Default::default()
        }
    }

    /// Two servers: "reader" on a and "writer" on b wait for the file that the other writes.
    pub fn world() -> Snapshot {
        Snapshot {
            servers: vec![
                server(
                    "a",
                    vec![client(10, "reader", &["/data/x"]), client(11, "idle", &[])],
                    vec![waiter(1, 10, "reader", "/data/y")],
                    "/data/x",
                ),
                server(
                    "b",
                    vec![client(20, "writer", &["/data/y"])],
                    vec![waiter(2, 20, "writer", "/data/x")],
                    "/data/y",
                ),
            ],
            taken: Some(std::time::SystemTime::now()),
            ..Default::default()
        }
    }

    fn of_reader(snapshot: &Snapshot) -> Cause {
        cause(snapshot, "a", &snapshot.servers[0].waiters[0])
    }

    #[test]
    fn a_wait_is_followed_to_its_cause() {
        let mut snapshot = world();
        let deadlock = of_reader(&snapshot);
        assert_eq!(deadlock.verdict, Verdict::Deadlock);
        assert_eq!(deadlock.chain.len(), 2);
        assert_eq!(deadlock.chain[0].waits_for.as_deref(), Some("/data/x"));

        // another app that writes the file, and is running, ends the wait
        let other = client(12, "other", &["/data/y"]);
        snapshot.servers[0].clients.push(other);
        assert_eq!(of_reader(&snapshot).verdict, Verdict::Running);
        snapshot.servers[0].clients.pop();

        snapshot.servers[1].waiters.clear();
        assert_eq!(of_reader(&snapshot).verdict, Verdict::Running);

        // the writer waits for a file that nobody writes
        snapshot.servers[1].waiters = vec![waiter(2, 20, "writer", "/nobody")];
        let stuck = of_reader(&snapshot);
        assert_eq!((stuck.verdict, stuck.chain.len()), (Verdict::NoProducer, 1));

        snapshot.servers[1].clients.clear();
        let alone = of_reader(&snapshot);
        assert_eq!((alone.verdict, alone.chain.len()), (Verdict::NoProducer, 0));
    }

    #[test]
    fn a_wait_without_a_file_has_no_known_cause() {
        let mut clone = waiter(1, 10, "x", "/y");
        clone.name = "clone of 77: its parent lets it continue".into();
        assert_eq!(cause(&world(), "a", &clone).verdict, Verdict::Unknown);
        assert_eq!(release_effect(&clone), "the new thread goes on");
    }
}
