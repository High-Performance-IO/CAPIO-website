//! The Headscale of a tailnet, by its REST API (`/api/v1`, as version 0.29 has it): its machines,
//! which are online, where to reach the control service of their CAPIO servers, and the changes
//! that the dashboard can make.

use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::protocol::Endpoint;

/// A node of the tailnet.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct HeadscaleNode {
    pub name: String,
    pub online: bool,
    pub addresses: Vec<String>,
    pub tags: Vec<String>,
    pub last_seen: String,
}

impl HeadscaleNode {
    /// Where its control service listens in the tailnet, on `port`: its first IPv4 address.
    pub fn endpoint(&self, port: u16) -> Option<Endpoint> {
        let address = self
            .addresses
            .iter()
            .find(|address| !address.contains(':'))
            .or_else(|| self.addresses.first())?;
        Some(Endpoint::Tcp(if address.contains(':') {
            format!("[{address}]:{port}")
        } else {
            format!("{address}:{port}")
        }))
    }
}

/// The nodes with `tag` in the answer of `GET /api/v1/node` (all of them if `tag` is empty).
pub fn parse_nodes(answer: &Value, tag: &str) -> Vec<HeadscaleNode> {
    let strings = |value: &Value| -> Vec<String> {
        value
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    };
    let mut nodes: Vec<HeadscaleNode> = answer["nodes"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .map(|node| {
            // Headscale has named the tags of a node in several ways across its releases
            let mut tags = strings(&node["tags"]);
            tags.extend(strings(&node["forcedTags"]));
            tags.extend(strings(&node["validTags"]));
            tags.sort();
            tags.dedup();
            let name = node["givenName"]
                .as_str()
                .or_else(|| node["name"].as_str())
                .unwrap_or_default();
            HeadscaleNode {
                name: name.to_string(),
                online: node["online"].as_bool().unwrap_or(false),
                addresses: strings(&node["ipAddresses"]),
                tags,
                last_seen: node["lastSeen"].as_str().unwrap_or_default().to_string(),
            }
        })
        .filter(|node| tag.is_empty() || node.tags.iter().any(|t| t == tag))
        .collect();
    nodes.sort_by(|a, b| a.name.cmp(&b.name));
    nodes
}

/// The REST API of a Headscale. The key can do everything there: it never leaves this process.
#[derive(Clone)]
pub struct Headscale {
    url: String,
    api_key: String,
    agent: ureq::Agent,
}

impl std::fmt::Debug for Headscale {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Headscale")
            .field("url", &self.url)
            .finish_non_exhaustive()
    }
}

/// A change to a tailnet. The machines, the users and the keys are named by their numbers.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(tag = "change", rename_all = "snake_case")]
pub enum Change {
    Rename {
        id: u64,
        name: String,
    },
    /// All the tags that the machine has from now on.
    Tags {
        id: u64,
        tags: Vec<String>,
    },
    /// The machine must log in again.
    Expire {
        id: u64,
    },
    /// The machine never has to log in again.
    KeepLogin {
        id: u64,
    },
    Delete {
        id: u64,
    },
    /// All the routes that are approved from now on.
    Routes {
        id: u64,
        routes: Vec<String>,
    },
    CreateKey {
        /// The user who owns the machines that join with the key, unless it has tags.
        user: Option<u64>,
        tags: Vec<String>,
        reusable: bool,
        ephemeral: bool,
        hours: u32,
    },
    ExpireKey {
        id: u64,
    },
    DeleteKey {
        id: u64,
    },
}

/// The longest that a join key lasts: a year.
const LONGEST_KEY_HOURS: u32 = 24 * 366;

/// The part of a join key that tells it apart, without what makes it work. Headscale hides the rest
/// of the keys itself, except of the ones made before it did.
fn masked(key: &str) -> String {
    if key.ends_with("***") {
        return key.to_string();
    }
    let start: String = key.chars().take(6).collect();
    format!("{start}…")
}

/// A machine as the page shows it.
fn machine(node: &Value) -> Value {
    json!({
        "id": node["id"], "name": node["givenName"], "hostname": node["name"],
        "user": node["user"]["name"], "online": node["online"].as_bool().unwrap_or(false),
        "last_seen": node["lastSeen"], "created": node["createdAt"], "expiry": node["expiry"],
        "addresses": node["ipAddresses"], "tags": node["tags"],
        "routes": node["availableRoutes"], "approved": node["approvedRoutes"],
    })
}

/// A join key as the page shows it.
fn join_key(key: &Value) -> Value {
    json!({
        "id": key["id"], "key": masked(key["key"].as_str().unwrap_or_default()),
        "user": key["user"]["name"], "tags": key["aclTags"],
        "reusable": key["reusable"].as_bool().unwrap_or(false),
        "ephemeral": key["ephemeral"].as_bool().unwrap_or(false),
        "used": key["used"].as_bool().unwrap_or(false),
        "expiry": key["expiration"], "created": key["createdAt"],
    })
}

/// Whether `name` can be the name of a machine: a label of DNS.
fn is_label(name: &str) -> bool {
    (1..=63).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !name.starts_with('-')
        && !name.ends_with('-')
}

fn check_tags(tags: &[String]) -> Result<()> {
    for tag in tags {
        let name = tag.strip_prefix("tag:").unwrap_or_default();
        ensure!(
            !name.is_empty() && !name.contains(|c: char| c.is_whitespace() || c.is_uppercase()),
            "{tag:?} is not a tag: write it as tag:name, in lower case"
        );
    }
    Ok(())
}

impl Headscale {
    pub fn new(url: &str, api_key: &str) -> Headscale {
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(10)))
            .http_status_as_error(false)
            .build()
            .into();
        Headscale {
            url: url.trim_end_matches('/').to_string(),
            api_key: api_key.to_string(),
            agent,
        }
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    /// Send a request to `path` of the API: its reply, or the reason that Headscale gives.
    fn call(&self, method: &str, path: &str, body: Option<Value>) -> Result<Value> {
        let request = ureq::http::Request::builder()
            .method(method)
            .uri(format!("{}/api/v1/{path}", self.url))
            .header("Authorization", format!("Bearer {}", self.api_key));
        let unreachable = || format!("cannot reach Headscale at {}", self.url);
        let mut response = match body {
            Some(body) => self.agent.run(
                request
                    .header("Content-Type", "application/json")
                    .body(body.to_string())?,
            ),
            // an empty text has a length, and no body at all would be sent in chunks
            None if method == "POST" => self.agent.run(request.body(String::new())?),
            None => self.agent.run(request.body(())?),
        }
        .with_context(unreachable)?;
        let status = response.status();
        let text = response.body_mut().read_to_string()?;
        let reply: Option<Value> = serde_json::from_str(&text).ok();
        if status.is_success() {
            return reply.context("the reply of Headscale is not JSON");
        }
        if status == 401 || status == 403 {
            bail!("Headscale refuses the API key: it may have expired");
        }
        let reason = reply.and_then(|reply| reply["message"].as_str().map(str::to_string));
        bail!(
            "{}",
            reason.unwrap_or_else(|| format!("Headscale answers {status} to {method} {path}"))
        )
    }

    /// The nodes with `tag`.
    pub fn nodes(&self, tag: &str) -> Result<Vec<HeadscaleNode>> {
        Ok(parse_nodes(&self.call("GET", "node", None)?, tag))
    }

    /// Every machine, join key and user, for the page.
    pub fn overview(&self) -> Result<Value> {
        let list = |path: &str, name: &str, show: fn(&Value) -> Value| -> Result<Vec<Value>> {
            let reply = self.call("GET", path, None)?;
            let rows = reply[name].as_array().map(Vec::as_slice);
            Ok(rows.unwrap_or_default().iter().map(show).collect())
        };
        let user = |user: &Value| json!({"id": user["id"], "name": user["name"]});
        Ok(json!({
            "machines": list("node", "nodes", machine)?,
            "keys": list("preauthkey", "preAuthKeys", join_key)?,
            "users": list("user", "users", user)?,
        }))
    }

    /// Make a change: the join key, if that is what it made.
    pub fn apply(&self, change: &Change) -> Result<Option<String>> {
        match change {
            Change::Rename { id, name } => {
                ensure!(
                    is_label(name),
                    "a name has 1 to 63 lower-case letters, digits and hyphens"
                );
                self.call("POST", &format!("node/{id}/rename/{name}"), None)?;
            }
            Change::Tags { id, tags } => {
                check_tags(tags)?;
                ensure!(!tags.is_empty(), "a tagged machine keeps at least one tag");
                let body = json!({"tags": tags});
                self.call("POST", &format!("node/{id}/tags"), Some(body))?;
            }
            Change::Expire { id } => {
                self.call("POST", &format!("node/{id}/expire"), None)?;
            }
            Change::KeepLogin { id } => {
                let path = format!("node/{id}/expire?disableExpiry=true");
                self.call("POST", &path, None)?;
            }
            Change::Delete { id } => {
                self.call("DELETE", &format!("node/{id}"), None)?;
            }
            Change::Routes { id, routes } => {
                let body = json!({"routes": routes});
                self.call("POST", &format!("node/{id}/approve_routes"), Some(body))?;
            }
            Change::CreateKey {
                user,
                tags,
                reusable,
                ephemeral,
                hours,
            } => {
                check_tags(tags)?;
                ensure!(
                    user.is_some() || !tags.is_empty(),
                    "a join key needs a user or a tag"
                );
                ensure!(
                    (1..=LONGEST_KEY_HOURS).contains(hours),
                    "a join key lasts from an hour to a year"
                );
                let expiration = chrono::Utc::now() + chrono::Duration::hours((*hours).into());
                let mut body = json!({"reusable": reusable, "ephemeral": ephemeral,
                    "expiration": expiration.to_rfc3339(), "aclTags": tags});
                if let Some(user) = user {
                    body["user"] = json!(user.to_string());
                }
                let reply = self.call("POST", "preauthkey", Some(body))?;
                let key = reply["preAuthKey"]["key"].as_str();
                return Ok(Some(key.context("Headscale sent no key")?.to_string()));
            }
            Change::ExpireKey { id } => {
                let body = json!({"id": id.to_string()});
                self.call("POST", "preauthkey/expire", Some(body))?;
            }
            Change::DeleteKey { id } => {
                self.call("DELETE", &format!("preauthkey?id={id}"), None)?;
            }
        }
        Ok(None)
    }
}

impl Change {
    /// What was done, for the events. `name` is that of the machine, if it is about one.
    pub fn done(&self, name: &str) -> String {
        match self {
            Change::Rename { name: new, .. } => format!("Renamed {name} to {new}"),
            Change::Tags { tags, .. } => format!("Tagged {name} with {}", tags.join(", ")),
            Change::Expire { .. } => format!("Expired the login of {name}"),
            Change::KeepLogin { .. } => format!("Disabled the login expiry of {name}"),
            Change::Delete { .. } => format!("Deleted {name} from the tailnet"),
            Change::Routes { routes, .. } if routes.is_empty() => {
                format!("Withdrew the routes of {name}")
            }
            Change::Routes { routes, .. } => {
                format!("Set the approved routes of {name} to {}", routes.join(", "))
            }
            Change::CreateKey { .. } => "Created a join key".into(),
            Change::ExpireKey { id } => format!("Expired the join key {id}"),
            Change::DeleteKey { id } => format!("Deleted the join key {id}"),
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    #[test]
    fn the_capio_servers_are_the_nodes_with_the_tag() {
        let answer = serde_json::json!({"nodes": [
            {"givenName": "b", "online": false, "ipAddresses": ["fd7a::2", "100.64.0.2"],
             "tags": ["tag:wf"], "lastSeen": "2026-12-22T10:00:00Z"},
            {"givenName": "a", "online": true, "ipAddresses": ["100.64.0.1"],
             "forcedTags": ["tag:wf"]},
            {"givenName": "laptop", "online": true, "ipAddresses": ["100.64.0.9"]}
        ]});
        let nodes = parse_nodes(&answer, "tag:wf");
        assert_eq!(nodes.len(), 2);
        assert_eq!(nodes[0].name, "a");
        assert!(nodes[0].online);
        assert_eq!(nodes[1].last_seen, "2026-12-22T10:00:00Z");
        assert_eq!(
            nodes[1].endpoint(7602),
            Some(Endpoint::Tcp("100.64.0.2:7602".into()))
        );
        assert_eq!(parse_nodes(&answer, "").len(), 3);
        let v6 = HeadscaleNode {
            addresses: vec!["fd7a::1".into()],
            ..Default::default()
        };
        assert_eq!(v6.endpoint(1), Some(Endpoint::Tcp("[fd7a::1]:1".into())));
        assert_eq!(HeadscaleNode::default().endpoint(1), None);
    }

    /// A Headscale that gives each request the next of `replies`, and the requests that it got.
    pub fn fake(replies: Vec<(u16, Value)>) -> (Headscale, std::thread::JoinHandle<Vec<String>>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let serve = std::thread::spawn(move || {
            let mut requests = Vec::new();
            for (status, reply) in replies {
                let (mut stream, _) = listener.accept().unwrap();
                let mut text = String::new();
                let mut buffer = [0; 4096];
                loop {
                    let read = stream.read(&mut buffer).unwrap();
                    text.push_str(std::str::from_utf8(&buffer[..read]).unwrap());
                    let Some((head, body)) = text.split_once("\r\n\r\n") else {
                        continue;
                    };
                    let head = head.to_lowercase();
                    let length = head.split("content-length: ").nth(1);
                    let length = length.map_or(0, |l| l.lines().next().unwrap().parse().unwrap());
                    if body.len() >= length {
                        assert!(head.contains("authorization: bearer k3y"));
                        let line = text.lines().next().unwrap().replace(" HTTP/1.1", "");
                        requests.push(format!("{line} {body}").trim().to_string());
                        break;
                    }
                }
                let reply = reply.to_string();
                write!(
                    stream,
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nConnection: close\r\n\
                     Content-Length: {}\r\n\r\n{reply}",
                    reply.len()
                )
                .unwrap();
            }
            requests
        });
        (Headscale::new(&url, "k3y"), serve)
    }

    #[test]
    fn each_change_is_a_request_of_the_api() {
        let changes = [
            json!({"change": "rename", "id": 7, "name": "node-1"}),
            json!({"change": "tags", "id": 7, "tags": ["tag:a", "tag:b"]}),
            json!({"change": "expire", "id": 7}),
            json!({"change": "keep_login", "id": 7}),
            json!({"change": "routes", "id": 7, "routes": ["10.0.0.0/8"]}),
            json!({"change": "delete", "id": 7}),
            json!({"change": "expire_key", "id": 3}),
            json!({"change": "delete_key", "id": 3}),
        ];
        let (headscale, serve) = fake(vec![(200, json!({})); changes.len()]);
        for change in changes {
            let change: Change = serde_json::from_value(change).unwrap();
            assert_eq!(headscale.apply(&change).unwrap(), None);
        }
        assert_eq!(
            serve.join().unwrap(),
            [
                "POST /api/v1/node/7/rename/node-1",
                r#"POST /api/v1/node/7/tags {"tags":["tag:a","tag:b"]}"#,
                "POST /api/v1/node/7/expire",
                "POST /api/v1/node/7/expire?disableExpiry=true",
                r#"POST /api/v1/node/7/approve_routes {"routes":["10.0.0.0/8"]}"#,
                "DELETE /api/v1/node/7",
                r#"POST /api/v1/preauthkey/expire {"id":"3"}"#,
                "DELETE /api/v1/preauthkey?id=3",
            ]
        );
    }

    #[test]
    fn a_new_join_key_is_returned_and_not_told_in_the_events() {
        let reply = json!({"preAuthKey": {"key": "hskey-auth-abc-secret"}});
        let (headscale, serve) = fake(vec![(200, reply)]);
        let change = Change::CreateKey {
            user: Some(2),
            tags: vec!["tag:capio".into()],
            reusable: true,
            ephemeral: false,
            hours: 24,
        };
        let key = headscale.apply(&change).unwrap().unwrap();
        assert_eq!(key, "hskey-auth-abc-secret");
        assert_eq!(change.done(""), "Created a join key");
        let request = &serve.join().unwrap()[0];
        let body: Value = serde_json::from_str(&request[request.find('{').unwrap()..]).unwrap();
        assert_eq!(body["user"], "2");
        assert_eq!(body["aclTags"], json!(["tag:capio"]));
        let expiration = body["expiration"].as_str().unwrap();
        assert!(chrono::DateTime::parse_from_rfc3339(expiration).is_ok());
    }

    #[test]
    fn a_wrong_change_is_not_sent() {
        // nothing listens there: a request would fail in another way
        let headscale = Headscale::new("http://127.0.0.1:1", "k3y");
        let error = |change: Value| {
            let change: Change = serde_json::from_value(change).unwrap();
            headscale.apply(&change).unwrap_err().to_string()
        };
        for name in ["", "a/b", "Node", "-a", "a?x=1", &"a".repeat(64)] {
            let change = json!({"change": "rename", "id": 1, "name": name});
            assert!(error(change).starts_with("a name has"), "{name}");
        }
        for tag in ["capio", "tag:", "tag:A", "tag:a b"] {
            let change = json!({"change": "tags", "id": 1, "tags": [tag]});
            assert!(error(change).contains("is not a tag"), "{tag}");
        }
        assert!(error(json!({"change": "tags", "id": 1, "tags": []})).contains("at least one tag"));
        let key = |user: Value, hours: u32| {
            json!({"change": "create_key", "user": user, "tags": [], "reusable": false,
                "ephemeral": false, "hours": hours})
        };
        assert!(error(key(json!(null), 1)).contains("a user or a tag"));
        assert!(error(key(json!(1), 0)).contains("an hour to a year"));
        assert!(error(json!({"change": "delete", "id": 1})).contains("cannot reach Headscale"));
    }

    #[test]
    fn the_page_gets_no_working_key() {
        let old = "0123456789abcdef0123456789abcdef0123456789abcdef";
        let nodes = json!({"nodes": [{"id": "1", "givenName": "a", "name": "a.local",
            "user": {"name": "u"}, "online": true, "machineKey": "mkey:x",
            "preAuthKey": {"key": old}}]});
        let keys = json!({"preAuthKeys": [
            {"id": "1", "key": old, "aclTags": []},
            {"id": "2", "key": "hskey-auth-abcdefghijkl-***", "used": true}
        ]});
        let users = json!({"users": [{"id": "4", "name": "u", "email": "u@example.org"}]});
        let (headscale, _serve) = fake(vec![(200, nodes), (200, keys), (200, users)]);
        let overview = headscale.overview().unwrap();
        let text = overview.to_string();
        assert!(!text.contains(old) && !text.contains("mkey") && !text.contains("k3y"));
        assert_eq!(overview["machines"][0]["hostname"], "a.local");
        assert_eq!(overview["keys"][0]["key"], "012345…");
        assert_eq!(overview["keys"][1]["key"], "hskey-auth-abcdefghijkl-***");
        assert_eq!(overview["users"], json!([{"id": "4", "name": "u"}]));
        assert!(!format!("{headscale:?}").contains("k3y"));
    }

    #[test]
    fn the_reason_of_headscale_is_told() {
        let reason = json!({"code": 5, "message": "node not found"});
        let replies = vec![
            (404, reason),
            (401, json!("Unauthorized")),
            (502, json!([])),
        ];
        let (headscale, _serve) = fake(replies);
        let error = || {
            let change = Change::Delete { id: 9 };
            headscale.apply(&change).unwrap_err().to_string()
        };
        assert_eq!(error(), "node not found");
        assert!(error().contains("refuses the API key"));
        assert!(error().contains("502"));
    }
}
