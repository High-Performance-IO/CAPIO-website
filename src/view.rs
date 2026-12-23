//! What the page is told: the state of the dashboard as JSON, in sections. The page gets a section
//! again only when it changed, so a workflow with many files costs little while nothing happens.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use crate::causes::{Verdict, cause, reason, release_effect, waiting, who};
use crate::format;
use crate::model::{TailnetLink, client_kind_label};
use crate::monitor::ServerSnapshot;
use crate::state::State;

/// The most files that the page gets. It says how many there are.
const MAX_FILES: usize = 5000;
/// The most connections of the history that the page gets, the last ones.
const MAX_HISTORY: usize = 2000;
/// A wait this long is worth a look.
const LONG_WAIT: f64 = 60.0;
/// How long two servers may ignore each other before it is a problem: they meet when they start.
const APART_AFTER_MS: i64 = 10_000;

/// The sections that change with every step of a measure or action.
pub const LIGHT: &[&str] = &["status", "health", "links", "events"];
/// The sections that change with the servers.
pub const HEAVY: &[&str] = &["servers", "apps", "blocked", "files", "history", "points"];

/// The section `name` of the page.
pub fn section(state: &State, name: &str) -> Value {
    match name {
        "status" => status(state),
        "health" => health(state),
        "links" => json!(state.links.values().collect::<Vec<_>>()),
        "events" => json!(state.events),
        "servers" => servers(state),
        "apps" => apps(state),
        "blocked" => blocked(state),
        "files" => files(state),
        "history" => history(state),
        "points" => points(state),
        _ => Value::Null,
    }
}

fn status(state: &State) -> Value {
    let snapshot = &state.snapshot;
    let instances: Vec<Value> = snapshot
        .instances
        .iter()
        .map(|i| json!({"pid": i.pid, "socket": i.socket}))
        .collect();
    let workflows: BTreeSet<&str> = snapshot
        .servers
        .iter()
        .filter_map(|server| Some(server.info.as_ref()?.workflow.as_str()))
        .collect();
    json!({
        "taken_ms": snapshot.taken.map(format::milliseconds),
        "late_after_ms": snapshot.servers.iter().map(|s| s.late_after.as_millis() as u64).max(),
        "nowhere": snapshot.nowhere,
        "unreachable": snapshot.unreachable,
        "instances": instances,
        "workflows": workflows,
        "measuring": state.measuring,
        "stopped": state.stopped,
    })
}

/// Whether two names are of the same machine: the tailnet writes them in lower case.
fn same(one: &str, other: &str) -> bool {
    one.eq_ignore_ascii_case(other)
}

/// A machine of the tailnet, as some server or Headscale tells of it.
#[derive(Default)]
struct Machine {
    online: bool,
    last_seen: String,
    addresses: Vec<String>,
    tags: Vec<String>,
}

/// The machines of the tailnet, by name.
fn machines(state: &State) -> BTreeMap<String, Machine> {
    let mut machines: BTreeMap<String, Machine> = BTreeMap::new();
    for server in &state.snapshot.servers {
        for link in server.peers.iter().flat_map(|peers| peers.tailnet_links()) {
            let machine = machines.entry(link.peer).or_default();
            machine.online |= link.online;
            machine.last_seen = link.last_seen;
        }
    }
    for node in &state.snapshot.headscale {
        let known = machines.keys().find(|name| same(name, &node.name)).cloned();
        let name = known.unwrap_or_else(|| node.name.clone());
        machines.insert(
            name,
            Machine {
                online: node.online,
                last_seen: node.last_seen.clone(),
                addresses: node.addresses.clone(),
                tags: node.tags.clone(),
            },
        );
    }
    machines
}

/// The state of a server that is in the snapshot. One that does not answer is offline when the
/// tailnet says that its machine is.
fn server_state(server: &ServerSnapshot, machines: &BTreeMap<String, Machine>) -> &'static str {
    let offline = || {
        let machine = machines.iter().find(|(name, _)| same(name, &server.node));
        machine.is_some_and(|(_, machine)| !machine.online)
    };
    match (&server.info, &server.error) {
        (Some(_), None) => "up",
        (Some(_), Some(_)) => "partial",
        _ if server.control_is_off() => "control_off",
        _ if offline() => "offline",
        _ => "no_answer",
    }
}

fn servers(state: &State) -> Value {
    let snapshot = &state.snapshot;
    let machines = machines(state);
    let machine = |node: &str| {
        let (_, machine) = machines.iter().find(|(name, _)| same(name, node))?;
        Some(
            json!({"online": machine.online, "last_seen": machine.last_seen,
            "addresses": machine.addresses, "tags": machine.tags}),
        )
    };
    let mut rows = Vec::new();
    for server in &snapshot.servers {
        let node = &server.node;
        let relay = snapshot
            .servers
            .iter()
            .find(|s| s.direct && s.via == server.via);
        let memory = &server.files.memory;
        let tailnet = server.peers.iter().flat_map(|peers| peers.tailnet_links());
        let tailnet: Vec<Value> = tailnet
            .map(|link| tailnet_link(state, node, link))
            .collect();
        rows.push(json!({
            "node": node,
            "state": server_state(server, &machines),
            "error": server.error,
            "direct": server.direct,
            "via": server.via,
            "relay": relay.map(|relay| &relay.node),
            "info": server.info,
            "apps": server.clients.len(),
            "blocked": waiting(server).count(),
            "files": memory.iter().filter(|file| !file.directory).count()
                + server.files.fs.iter().filter(|file| !file.directory).count(),
            "uncommitted": memory.iter().filter(|f| !f.directory && !f.committed).count()
                + server.files.fs.iter().filter(|f| !f.directory && !f.committed).count(),
            "files_truncated": server.files.truncated,
            "stored": memory.iter().map(|file| file.stored).sum::<i64>(),
            "sees": server.peers.as_ref().map(|peers| &peers.nodes),
            "network_error": server.peers.as_ref().and_then(|peers| peers.status_error.as_ref()),
            "tailnet": tailnet,
            "machine": machine(node),
            "answered_ms": state.answered.get(node),
            "late_after_ms": server.late_after.as_millis() as u64,
            "listed_ms": server.lists_taken.map(format::milliseconds),
            "local": snapshot.instances.iter().any(|instance| {
                let pid = server.info.as_ref().map(|info| info.pid);
                server.direct && instance.pid.is_some() && instance.pid.map(i64::from) == pid
            }),
        }));
    }
    for (node, since) in &state.lost {
        let offline = machines
            .iter()
            .any(|(name, machine)| same(name, node) && !machine.online);
        rows.push(json!({
            "node": node,
            "state": if offline { "offline" } else { "gone" },
            "since_ms": since,
            "machine": machine(node),
            "answered_ms": state.answered.get(node),
        }));
    }
    for (name, found) in &machines {
        let listed = |row: &Value| row["node"].as_str().is_some_and(|node| same(node, name));
        if !rows.iter().any(listed) {
            rows.push(json!({
                "node": name,
                "state": if found.online { "no_server" } else { "offline" },
                "machine": machine(name),
            }));
        }
    }
    json!(rows)
}

/// The path of the tailnet from `node` to a peer, with its traffic.
fn tailnet_link(state: &State, node: &str, link: TailnetLink) -> Value {
    let key = (node.to_string(), link.peer.clone());
    let speed = |growth: Option<&crate::state::Growth>| growth.map_or(0.0, |g| g.per_second);
    json!({
        "peer": link.peer,
        "online": link.online,
        "direct": link.direct,
        "relay": link.relay,
        "received": link.rx_bytes,
        "sent": link.tx_bytes,
        "received_per_second": speed(state.received.get(&key)),
        "sent_per_second": speed(state.sent.get(&key)),
    })
}

/// The speeds of every connection since it started. It is long, so the page asks for it once, and
/// adds the last speeds of the servers to it.
pub fn traffic(state: &State) -> Value {
    let mut nodes: BTreeMap<&str, BTreeMap<&str, Value>> = BTreeMap::new();
    for ((node, peer), points) in &state.traffic {
        nodes.entry(node).or_default().insert(peer, json!(points));
    }
    json!(nodes)
}

fn apps(state: &State) -> Value {
    let mut rows = Vec::new();
    for server in &state.snapshot.servers {
        for client in &server.clients {
            let waiter = waiting(server).find(|waiter| waiter.client == client.tid);
            let entry = server
                .history
                .iter()
                .rev()
                .find(|entry| entry.tid == client.tid && entry.disconnected_ms.is_none());
            rows.push(json!({
                "node": server.node,
                "app": client.app,
                "pid": client.pid,
                "tid": client.tid,
                "kind": client.kind,
                "through": client_kind_label(&client.kind, &client.variant),
                "writes": client.produced,
                "waiter": waiter.map(|waiter| waiter.id),
                "connected_ms": entry.map(|entry| entry.connected_ms),
            }));
        }
    }
    json!(rows)
}

fn history(state: &State) -> Value {
    let mut entries: Vec<_> = state
        .snapshot
        .servers
        .iter()
        .flat_map(|server| server.history.iter().map(|entry| (&server.node, entry)))
        .collect();
    entries.sort_by_key(|(_, entry)| std::cmp::Reverse(entry.connected_ms));
    let rows = entries.iter().take(MAX_HISTORY).map(|(node, entry)| {
        json!({
            "node": node,
            "app": entry.app,
            "pid": entry.pid,
            "tid": entry.tid,
            "kind": entry.kind,
            "through": client_kind_label(&entry.kind, &entry.variant),
            "connected_ms": entry.connected_ms,
            "left_ms": entry.disconnected_ms,
        })
    });
    json!({"rows": rows.collect::<Vec<_>>(), "total": entries.len()})
}

fn files(state: &State) -> Value {
    let mut rows = Vec::new();
    let mut total = 0;
    let writing = |node: &str, memory: bool, path: &str| {
        let key = (node.to_string(), memory, path.to_string());
        let growth = state.files.get(&key);
        growth.map(|g| json!({"per_second": g.per_second, "changed_ms": g.changed_ms}))
    };
    for server in &state.snapshot.servers {
        let node = &server.node;
        total += server.files.memory.len() + server.files.fs.len();
        for file in &server.files.memory {
            if rows.len() < MAX_FILES {
                rows.push(json!({
                    "node": node, "path": file.path, "memory": true,
                    "directory": file.directory, "committed": file.committed,
                    "size": file.size, "stored": file.stored, "home": file.home,
                    "open": file.open, "writing": writing(node, true, &file.path),
                }));
            }
        }
        for file in &server.files.fs {
            if rows.len() < MAX_FILES {
                rows.push(json!({
                    "node": node, "path": file.path, "memory": false,
                    "directory": file.directory, "committed": file.committed,
                    "size": file.size, "home": node, "open": [],
                    "writing": writing(node, false, &file.path),
                }));
            }
        }
    }
    json!({"rows": rows, "total": total})
}

fn blocked(state: &State) -> Value {
    let snapshot = &state.snapshot;
    let mut waiters: Vec<_> = state.waiters().collect();
    waiters.sort_by(|(_, a), (_, b)| b.seconds.total_cmp(&a.seconds));
    let rows = waiters.into_iter().map(|(node, waiter)| {
        let path = waiter.path();
        let holders: Vec<Value> = snapshot
            .servers
            .iter()
            .flat_map(|server| {
                let memory = server.files.memory.iter().map(|file| {
                    (
                        true,
                        &file.path,
                        file.committed,
                        file.directory,
                        file.size,
                        &file.home,
                    )
                });
                let disk = server.files.fs.iter().map(|file| {
                    let home = &server.node;
                    (
                        false,
                        &file.path,
                        file.committed,
                        file.directory,
                        file.size,
                        home,
                    )
                });
                memory
                    .chain(disk)
                    .filter(|(_, held, ..)| Some(held.as_str()) == path)
                    .map(|(memory, _, committed, directory, size, home)| {
                        json!({"node": server.node, "memory": memory, "committed": committed,
                            "directory": directory, "size": size, "home": home})
                    })
            })
            .collect();
        json!({
            "node": node,
            "id": waiter.id,
            "who": who(waiter),
            "app": waiter.app,
            "tid": waiter.client,
            "name": waiter.name,
            "request": waiter.request(),
            "path": path,
            "reason": reason(waiter),
            "seconds": waiter.seconds,
            "taken_ms": snapshot.server(node).and_then(|s| s.taken).map(format::milliseconds),
            "releasable": waiter.releasable,
            "effect": release_effect(waiter),
            "holders": holders,
            "cause": cause(snapshot, node, waiter),
        })
    });
    json!(rows.collect::<Vec<_>>())
}

fn points(state: &State) -> Value {
    let rows = state.points.iter();
    json!(
        rows.map(|p| json!([p.ms, p.servers, p.apps, p.blocked, p.stored]))
            .collect::<Vec<_>>()
    )
}

/// What is wrong, the worst first. `level` is `bad` or `warn`; `view` and `key` tell where the page
/// shows more.
fn health(state: &State) -> Value {
    let mut problems: Vec<(bool, Value)> = Vec::new();
    let mut add = |bad: bool, text: String, detail: String, view: &str, key: Value| {
        let level = if bad { "bad" } else { "warn" };
        let problem = json!({"level": level, "text": text, "detail": detail, "view": view,
            "key": key});
        problems.push((bad, problem));
    };
    let snapshot = &state.snapshot;
    if !snapshot.nowhere {
        for error in &snapshot.unreachable {
            let text = "Server unreachable".to_string();
            add(true, text, error.clone(), "overview", Value::Null);
        }
    }
    let machines = machines(state);
    for server in &snapshot.servers {
        let (node, key) = (&server.node, json!(server.node));
        let error = server.error.clone().unwrap_or_default();
        match server_state(server, &machines) {
            "no_answer" => add(true, format!("{node}: no reply"), error, "server", key),
            "offline" => {
                let detail = "Not connected to the tailnet.".to_string();
                add(true, format!("{node} is offline"), detail, "server", key);
            }
            "partial" => {
                let text = format!("{node}: some requests fail");
                add(false, text, error, "server", key);
            }
            "control_off" => {
                let text = format!("{node}: control service off");
                let detail = "Restart it with -o capio.control.enabled=true.";
                add(false, text, detail.into(), "server", key);
            }
            _ => {}
        }
        if let Some(error) = server.peers.as_ref().and_then(|p| p.status_error.clone()) {
            let text = format!("{node}: network status unavailable");
            add(false, text, error, "server", json!(node));
        }
    }
    for node in state.lost.keys() {
        let detail = "No server lists it: it ended, or its network is down.";
        add(
            true,
            format!("{node} is gone"),
            detail.into(),
            "server",
            json!(node),
        );
    }
    for ((a, b), since) in &state.apart {
        let now = snapshot.taken.map_or(0, format::milliseconds);
        if now - since >= APART_AFTER_MS {
            let detail = "Files cannot move between them.".to_string();
            let text = format!("{a} and {b} are not connected");
            add(true, text, detail, "network", json!([a, b]));
        }
    }
    let mut deadlocks: BTreeSet<Vec<(String, i64)>> = BTreeSet::new();
    let mut hopeless = Vec::new();
    let mut long = Vec::new();
    for (node, waiter) in state.waiters() {
        let cause = cause(snapshot, node, waiter);
        let key = json!([node, waiter.id]);
        match cause.verdict {
            Verdict::Deadlock => {
                // each app of the circle finds it: it counts once
                let last = cause.chain.last();
                let last = last.map(|p| (p.node.clone(), p.tid)).unwrap_or_default();
                let at = |p: &crate::causes::Producer| (p.node.clone(), p.tid) == last;
                let start = cause.chain.iter().position(at).unwrap_or(0);
                let start = if start + 1 < cause.chain.len() {
                    start + 1
                } else {
                    0
                };
                let circle = &cause.chain[start..];
                let mut members: Vec<(String, i64)> =
                    circle.iter().map(|p| (p.node.clone(), p.tid)).collect();
                members.sort();
                members.dedup();
                if deadlocks.insert(members) {
                    let mut names: Vec<&str> = circle.iter().map(|p| p.app.as_str()).collect();
                    names.sort_unstable();
                    let text = if names.len() == 1 {
                        format!("Deadlock: {} waits for its own file", names[0])
                    } else {
                        format!("Deadlock: {}", names.join(" and "))
                    };
                    let detail = "Release an app or commit a file to break it.";
                    add(true, text, detail.into(), "blocked", key);
                }
            }
            Verdict::NoProducer if waiter.seconds >= LONG_WAIT => hopeless.push((waiter, key)),
            _ if waiter.seconds >= LONG_WAIT => long.push((waiter, key)),
            _ => {}
        }
    }
    let groups = [
        (hopeless, "waits for a file with no writer", true),
        (long, "blocked for over a minute", false),
    ];
    for (mut group, what, bad) in groups {
        group.sort_by(|(a, _), (b, _)| b.seconds.total_cmp(&a.seconds));
        let count = group.len();
        if let Some((waiter, key)) = group.into_iter().next() {
            let first = who(waiter);
            let (text, key) = match count {
                1 => (format!("{first} {what}"), key),
                2 => (format!("{first} {what} (+1 more)"), Value::Null),
                _ => (format!("{first} {what} (+{} more)", count - 1), Value::Null),
            };
            let since = format::duration(waiter.seconds);
            add(
                bad,
                text,
                format!("For {since}: {}", waiter.name),
                "blocked",
                key,
            );
        }
    }
    for server in snapshot.servers.iter().filter(|s| s.files.truncated) {
        let text = format!("{}: file list truncated", server.node);
        add(false, text, String::new(), "files", Value::Null);
    }
    problems.sort_by_key(|(bad, _)| !bad);
    json!(problems.into_iter().map(|(_, p)| p).collect::<Vec<_>>())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::causes::tests::{client, waiter, world};
    use crate::model::Peers;
    use crate::state::tests::state_with;

    fn texts(state: &State) -> Vec<String> {
        let health = health(state);
        let problems = health.as_array().unwrap().iter();
        problems
            .map(|p| p["text"].as_str().unwrap().to_string())
            .collect()
    }

    #[test]
    fn a_deadlock_is_told_once() {
        let found = texts(&state_with(world()));
        assert_eq!(found, ["Deadlock: reader and writer"]);
    }

    #[test]
    fn a_healthy_workflow_has_no_problems() {
        let mut snapshot = world();
        snapshot.servers[1].waiters.clear();
        snapshot.servers[0].waiters[0].seconds = 5.0;
        assert_eq!(texts(&state_with(snapshot)), Vec::<String>::new());
    }

    #[test]
    fn waits_that_nobody_ends_are_told_together() {
        let mut snapshot = world();
        snapshot.servers[1].waiters.clear();
        snapshot.servers[0].clients = vec![client(1, "x", &[]), client(2, "y", &[])];
        snapshot.servers[0].waiters = vec![waiter(3, 1, "x", "/p"), waiter(4, 2, "y", "/q")];
        let found = texts(&state_with(snapshot));
        assert_eq!(found.len(), 1);
        assert!(found[0].starts_with("x (1) waits") && found[0].ends_with("(+1 more)"));
    }

    #[test]
    fn the_machines_that_are_offline_are_listed_as_such() {
        let mut snapshot = world();
        let peers: Peers = serde_json::from_value(json!({
            "nodes": ["a", "b"],
            "status": {"Peer": {
                "1": {"HostName": "B", "Online": true, "RxBytes": 5},
                "2": {"HostName": "far", "Online": false, "LastSeen": "2026-12-23T07:10:44Z"},
                "3": {"HostName": "phone", "Online": true}
            }}
        }))
        .unwrap();
        snapshot.servers[0].peers = Some(peers);
        snapshot.servers[1].info = None;
        snapshot.servers[1].error = Some("the control service is not enabled".into());
        let state = state_with(snapshot);
        let servers = servers(&state);
        let of: BTreeMap<&str, &str> = servers
            .as_array()
            .unwrap()
            .iter()
            .map(|s| (s["node"].as_str().unwrap(), s["state"].as_str().unwrap()))
            .collect();
        let expected = [
            ("a", "up"),
            ("b", "control_off"),
            ("far", "offline"),
            ("phone", "no_server"),
        ];
        assert_eq!(of, BTreeMap::from(expected));
        // a machine that never had a server is not a problem
        assert!(!texts(&state).iter().any(|text| text.contains("far")));
    }

    #[test]
    fn every_section_is_written() {
        let state = state_with(world());
        for name in LIGHT.iter().chain(HEAVY) {
            assert!(!section(&state, name).is_null(), "{name}");
        }
        let blocked = blocked(&state);
        assert_eq!(blocked[0]["cause"]["verdict"], "deadlock");
        assert_eq!(blocked[0]["holders"][0]["node"], "b");
        assert_eq!(files(&state)["total"], 2);
        assert_eq!(apps(&state)[0]["waiter"], 1);
    }
}
