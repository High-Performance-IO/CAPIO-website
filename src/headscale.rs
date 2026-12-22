//! The nodes of a Headscale tailnet: which CAPIO servers exist, which are online, and where to
//! reach their control service inside the tailnet.

use std::time::Duration;

use anyhow::{Context, Result};
use serde::Serialize;
use serde_json::Value;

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

/// The nodes with `tag` of the Headscale at `url`, read with its API key.
pub fn list_nodes(url: &str, api_key: &str, tag: &str) -> Result<Vec<HeadscaleNode>> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(10)))
        .build()
        .into();
    let answer: Value = agent
        .get(&format!("{}/api/v1/node", url.trim_end_matches('/')))
        .header("Authorization", &format!("Bearer {api_key}"))
        .call()
        .with_context(|| format!("cannot list the nodes of {url}"))?
        .body_mut()
        .read_json()
        .context("the node list of Headscale is not JSON")?;
    Ok(parse_nodes(&answer, tag))
}

#[cfg(test)]
mod tests {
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
}
