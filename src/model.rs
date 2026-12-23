//! What the servers answer, as the monitor reads it.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The reply to INFO.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Info {
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub protocol: i64,
    #[serde(default)]
    pub pid: i64,
    #[serde(default)]
    pub workflow: String,
    #[serde(default)]
    pub backend: String,
    #[serde(default)]
    pub discovery: String,
    #[serde(default)]
    pub root: String,
    #[serde(default)]
    pub uptime_s: f64,
    #[serde(default)]
    pub clients: u64,
    #[serde(default)]
    pub files: u64,
    #[serde(default)]
    pub waiters: u64,
    #[serde(default)]
    pub threads: u64,
}

/// The reply to PEERS.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Peers {
    #[serde(default)]
    pub backend: String,
    #[serde(default)]
    pub nodes: Vec<String>,
    /// The status of the network of the backend: the JSON of Tailscale with the tailnet backend.
    #[serde(default)]
    pub status: Value,
    #[serde(default)]
    pub status_error: Option<String>,
}

/// A link of a tailnet node to a peer, from the status of Tailscale.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct TailnetLink {
    pub peer: String,
    pub online: bool,
    /// The address the peer is reached at directly, empty when the traffic is relayed.
    pub direct: String,
    /// The DERP region that relays the traffic, when there is no direct path.
    pub relay: String,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
    pub last_handshake: String,
    /// When the peer was last seen in the tailnet, if it is offline.
    pub last_seen: String,
}

impl Peers {
    /// The name of the machine of the node in the tailnet, which need not be that of the node.
    pub fn host(&self) -> Option<&str> {
        let name = self.status.get("Self")?.get("HostName")?.as_str()?;
        Some(name).filter(|name| !name.is_empty())
    }

    /// The links of the node to its tailnet peers, if the backend is a tailnet.
    pub fn tailnet_links(&self) -> Vec<TailnetLink> {
        let Some(peers) = self.status.get("Peer").and_then(Value::as_object) else {
            return Vec::new();
        };
        let mut links: Vec<TailnetLink> = peers
            .values()
            .map(|peer| {
                let text = |key: &str| peer[key].as_str().unwrap_or_default().to_string();
                TailnetLink {
                    peer: {
                        let host = text("HostName");
                        if host.is_empty() {
                            text("DNSName")
                        } else {
                            host
                        }
                    },
                    online: peer["Online"].as_bool().unwrap_or(false),
                    direct: text("CurAddr"),
                    relay: text("Relay"),
                    rx_bytes: peer["RxBytes"].as_u64().unwrap_or(0),
                    tx_bytes: peer["TxBytes"].as_u64().unwrap_or(0),
                    last_handshake: text("LastHandshake"),
                    last_seen: text("LastSeen"),
                }
            })
            .collect();
        links.sort_by(|a, b| a.peer.cmp(&b.peer));
        links
    }
}

/// A client of a server, in the reply to CLIENTS.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
pub struct ClientEntry {
    pub tid: i64,
    pub pid: i64,
    pub app: String,
    #[serde(default)]
    pub variant: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub produced: Vec<String>,
}

/// How a client talks to CAPIO, from its kind and variant.
pub fn client_kind_label(kind: &str, variant: &str) -> String {
    match kind {
        "posix-memory" => "CAPIO mem".into(),
        "posix-fs" => "CAPIO fs".into(),
        "libcapio" => "libcapio".into(),
        "pycapio" => "PyCAPIO".into(),
        "" => match variant {
            "memory" => "mem (old client)".into(),
            "fs" => "fs (old client)".into(),
            _ => "unknown".into(),
        },
        other => other.to_string(),
    }
}

/// A client that connected, in the reply to HISTORY.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct HistoryEntry {
    pub tid: i64,
    pub pid: i64,
    pub app: String,
    #[serde(default)]
    pub variant: String,
    #[serde(default)]
    pub kind: String,
    pub connected_ms: i64,
    #[serde(default)]
    pub disconnected_ms: Option<i64>,
}

/// An open descriptor of a file.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct OpenDescriptor {
    pub tid: i64,
    pub fd: i64,
}

/// A file held in memory by a server.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct MemoryFile {
    pub path: String,
    #[serde(default)]
    pub directory: bool,
    #[serde(default)]
    pub committed: bool,
    #[serde(default)]
    pub size: i64,
    #[serde(default)]
    pub stored: i64,
    #[serde(default)]
    pub home: String,
    #[serde(default)]
    pub open: Vec<OpenDescriptor>,
}

/// A file of the FS variant, on the file system of a server.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct FsFile {
    pub path: String,
    #[serde(default)]
    pub directory: bool,
    #[serde(default)]
    pub committed: bool,
    #[serde(default)]
    pub size: i64,
}

/// The reply to FILES.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Files {
    #[serde(default)]
    pub memory: Vec<MemoryFile>,
    #[serde(default)]
    pub fs: Vec<FsFile>,
    #[serde(default)]
    pub truncated: bool,
}

/// A thread of a server, in the reply to WAITERS.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Waiter {
    pub id: u64,
    pub kind: String,
    pub name: String,
    #[serde(default)]
    pub seconds: f64,
    #[serde(default)]
    pub client: i64,
    #[serde(default)]
    pub app: Option<String>,
    #[serde(default)]
    pub releasable: bool,
    #[serde(default)]
    pub released: bool,
}

impl Waiter {
    /// The path the waiter waits on, from its name: "<request> of <path> by|for <who>: <what>".
    pub fn path(&self) -> Option<&str> {
        let rest = self.name.split_once(" of ")?.1;
        let end = rest.rfind(" by ").or_else(|| rest.rfind(" for "))?;
        Some(&rest[..end])
    }

    /// The request that waits, from its name.
    pub fn request(&self) -> &str {
        self.name
            .split_once(" of ")
            .map_or(self.name.as_str(), |(request, _)| request)
    }

    /// What it waits for, from its name.
    pub fn waits_for(&self) -> &str {
        self.name.rsplit_once(": ").map_or("", |(_, what)| what)
    }
}

/// The reply to PING with a node.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Ping {
    pub to: String,
    pub rounds: i64,
    pub rtt_us_min: f64,
    pub rtt_us_median: f64,
    pub rtt_us_avg: f64,
    pub rtt_us_max: f64,
}

/// The reply to PROBE with a node.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Probe {
    pub to: String,
    pub bytes: i64,
    pub seconds: f64,
    pub rtt_us: f64,
    pub mbit_s: f64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_waiter_name_gives_its_request_path_and_reason() {
        let waiter = Waiter {
            name: "open of /a dir/b by 1234: its creation".into(),
            ..Default::default()
        };
        assert_eq!(waiter.request(), "open");
        assert_eq!(waiter.path(), Some("/a dir/b"));
        assert_eq!(waiter.waits_for(), "its creation");
        let remote = Waiter {
            name: "read of /x for node1: its data".into(),
            ..Default::default()
        };
        assert_eq!(remote.path(), Some("/x"));
        let clone = Waiter {
            name: "clone of 77: its parent lets it continue".into(),
            ..Default::default()
        };
        assert_eq!(clone.path(), None);
    }

    #[test]
    fn the_kind_of_a_client_is_named_for_people() {
        assert_eq!(client_kind_label("pycapio", "memory"), "PyCAPIO");
        assert_eq!(client_kind_label("posix-fs", "fs"), "CAPIO fs");
        assert_eq!(client_kind_label("", "memory"), "mem (old client)");
        assert_eq!(client_kind_label("my-lib", "memory"), "my-lib");
    }

    #[test]
    fn the_tailnet_links_come_from_the_status_of_tailscale() {
        let peers: Peers = serde_json::from_value(serde_json::json!({
            "backend": "tailnet",
            "nodes": ["a", "b"],
            "status": {"Peer": {
                "k2": {"HostName": "b", "Online": true, "CurAddr": "", "Relay": "fra",
                       "RxBytes": 10, "TxBytes": 20},
                "k1": {"HostName": "a", "Online": true, "CurAddr": "1.2.3.4:41641", "Relay": ""}
            }}
        }))
        .unwrap();
        let links = peers.tailnet_links();
        assert_eq!(links.len(), 2);
        assert_eq!(links[0].peer, "a");
        assert_eq!(links[0].direct, "1.2.3.4:41641");
        assert_eq!(links[1].relay, "fra");
        assert_eq!(links[1].tx_bytes, 20);
        assert!(Peers::default().tailnet_links().is_empty());
    }
}
