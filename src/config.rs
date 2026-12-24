//! The configuration of a CAPIO workflow, as its servers resolve it.
//!
//! A running server tells its configuration (CONFIG). When none runs on this machine, the monitor
//! resolves `capio.yaml` with the class of the servers, `RuntimeConfiguration`: the defaults, the
//! `CAPIO_*` variables, the file and the `-o` overrides.

use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use serde_json::{Map, Value};

use crate::configuration::RuntimeConfiguration;
use crate::protocol::Endpoint;

/// The name of a workflow when nothing sets it, as in CAPIO.
pub const DEFAULT_WORKFLOW_NAME: &str = "CAPIO";

/// The resolved configuration of a workflow, by dotted key (`capio.control.token`).
#[derive(Clone, Debug, Default)]
pub struct CapioConfig {
    values: Map<String, Value>,
}

impl CapioConfig {
    /// Resolve `file` and the `-o` overrides.
    pub fn resolve(file: &Path, overrides: &[String]) -> Result<Self> {
        let text = std::fs::read_to_string(file)?;
        let values = RuntimeConfiguration::new(&text, overrides)?.values;
        Ok(CapioConfig { values })
    }

    /// The configuration in the reply of a server to CONFIG, which hides its secrets.
    pub fn from_reply(reply: Value) -> Self {
        match reply {
            Value::Object(values) => CapioConfig { values },
            _ => CapioConfig::default(),
        }
    }

    /// The value of `key`, if set.
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.values.get(key)
    }

    fn text(&self, key: &str) -> String {
        self.get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    }

    fn number(&self, key: &str) -> i64 {
        self.get(key).and_then(Value::as_i64).unwrap_or(0)
    }

    /// Whether the servers run the control service.
    pub fn control_enabled(&self) -> bool {
        self.get("capio.control.enabled")
            .and_then(Value::as_bool)
            .unwrap_or(false)
    }

    /// The name of the workflow: `capiocl.workflow_name`, or the `name` of the CAPIO-CL file.
    pub fn workflow_name(&self) -> String {
        let name = self.text("capiocl.workflow_name");
        if !name.is_empty() {
            return name;
        }
        let path = self.text("capiocl.config_path");
        if !path.is_empty()
            && let Ok(text) = std::fs::read_to_string(&path)
            && let Ok(json) = serde_json::from_str::<Value>(&text)
            && let Some(name) = json["name"].as_str()
        {
            return name.to_string();
        }
        DEFAULT_WORKFLOW_NAME.to_string()
    }

    /// The Unix socket of the control service, as the server makes it.
    pub fn control_socket(&self) -> PathBuf {
        let socket = self.text("capio.control.socket");
        if socket.is_empty() {
            PathBuf::from(format!("/tmp/capio_control_{}.sock", self.workflow_name()))
        } else {
            PathBuf::from(socket)
        }
    }

    /// The TCP address of the control service, if any, with a wildcard host made local.
    pub fn control_address(&self) -> Option<String> {
        let address = self.text("capio.control.address");
        if address.is_empty() {
            return None;
        }
        let (host, port) = address.rsplit_once(':')?;
        Some(match host {
            "" | "0.0.0.0" => format!("127.0.0.1:{port}"),
            "[::]" | "::" => format!("[::1]:{port}"),
            _ => address.clone(),
        })
    }

    /// The token of the control service, if any.
    pub fn control_token(&self) -> Option<String> {
        Some(self.text("capio.control.token")).filter(|token| !token.is_empty())
    }

    /// The port of the control service inside the tailnet, 0 if none.
    pub fn control_tailnet_port(&self) -> u16 {
        u16::try_from(self.number("capio.control.tailnet_port")).unwrap_or(0)
    }

    /// The URL of Headscale: the control URL of the tailnet backend.
    pub fn headscale_url(&self) -> Option<String> {
        let url = self.text("capio.backend.config.tailnet.control_url");
        Some(url).filter(|url| !url.is_empty())
    }

    /// The tag that the CAPIO servers have in Headscale. It is empty unless the configuration sets
    /// one, and then every machine counts.
    pub fn headscale_tag(&self) -> String {
        self.text("capio.discovery.config.headscale.tag")
    }

    /// Where the servers of a configuration that the user pointed at listen, even if none does yet.
    pub fn places(&self) -> Result<Vec<Endpoint>> {
        if !self.control_enabled() {
            bail!(
                "its control service is off: set capio.control.enabled to true in it, and start \
                 the servers again"
            );
        }
        let socket = Endpoint::Unix(self.control_socket());
        let address = self.control_address().map(Endpoint::Tcp);
        Ok(std::iter::once(socket).chain(address).collect())
    }

    /// Where a monitor on this host reaches the servers: the socket, if it is here, and the TCP
    /// address. Nowhere if their control service is off.
    pub fn endpoints(&self) -> Vec<Endpoint> {
        let mut endpoints = Vec::new();
        if !self.control_enabled() {
            return endpoints;
        }
        let socket = self.control_socket();
        if socket.exists() {
            endpoints.push(Endpoint::Unix(socket));
        }
        if let Some(address) = self.control_address() {
            endpoints.push(Endpoint::Tcp(address));
        }
        endpoints
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn printed(json: &str) -> CapioConfig {
        CapioConfig::from_reply(serde_json::from_str(json).unwrap())
    }

    const PRINTED: &str = r#"{"capio.backend.selected":"tailnet",
        "capio.backend.config.tailnet.control_url":"https://hs.example.org",
        "capio.control.address":"0.0.0.0:7700","capio.control.enabled":true,
        "capio.control.socket":"","capio.control.tailnet_port":7602,
        "capio.control.token":"secret","capio.discovery.config.headscale.tag":"",
        "capiocl.workflow_name":"Demo wf"}"#;

    #[test]
    fn the_settings_of_the_monitor_come_from_the_resolved_configuration() {
        let config = printed(PRINTED);
        assert!(config.control_enabled());
        assert_eq!(config.workflow_name(), "Demo wf");
        assert_eq!(
            config.control_socket(),
            PathBuf::from("/tmp/capio_control_Demo wf.sock")
        );
        assert_eq!(config.control_address().as_deref(), Some("127.0.0.1:7700"));
        assert_eq!(config.control_token().as_deref(), Some("secret"));
        assert_eq!(config.control_tailnet_port(), 7602);
        assert_eq!(
            config.headscale_url().as_deref(),
            Some("https://hs.example.org")
        );
        assert_eq!(config.headscale_tag(), "");
        let tagged = r#"{"capio.discovery.config.headscale.tag":"tag:demo"}"#;
        let tagged = printed(tagged);
        assert_eq!(tagged.headscale_tag(), "tag:demo");
        // the socket is not on this host: only the TCP address is reachable
        assert_eq!(
            config.endpoints(),
            vec![Endpoint::Tcp("127.0.0.1:7700".into())]
        );
    }

    #[test]
    fn the_defaults_are_those_of_capio() {
        let config = printed("{}");
        assert!(!config.control_enabled());
        assert_eq!(config.workflow_name(), DEFAULT_WORKFLOW_NAME);
        assert_eq!(config.control_address(), None);
        assert_eq!(config.control_token(), None);
    }

    #[test]
    fn the_workflow_name_can_come_from_the_capio_cl_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("workflow.json");
        std::fs::write(&file, r#"{"name":"FromFile"}"#).unwrap();
        let config = CapioConfig::from_reply(
            serde_json::json!({"capiocl.config_path": file.to_str().unwrap()}),
        );
        assert_eq!(config.workflow_name(), "FromFile");
    }

    #[test]
    fn a_file_is_resolved_with_the_overrides() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("capio.yaml");
        std::fs::write(
            &file,
            "capio:\n  cache:\n    lines: 20\n    line_size: 100\n",
        )
        .unwrap();
        let config = CapioConfig::resolve(&file, &["capio.cache.lines=30".into()]).unwrap();
        assert_eq!(config.number("capio.cache.lines"), 30);
        assert_eq!(config.number("capio.cache.line_size"), 100);
        assert_eq!(config.text("capio.discovery.selected"), "mcast"); // the default
        assert!(CapioConfig::resolve(&file, &["capio.nothing=1".into()]).is_err());
        assert!(CapioConfig::resolve(&dir.path().join("missing"), &[]).is_err());
    }
}
