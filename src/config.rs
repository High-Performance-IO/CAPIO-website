//! The configuration of a CAPIO workflow, as its servers resolve it.
//!
//! A running server tells its configuration (CONFIG). When none runs on this machine, the monitor
//! asks `capio_server --print-config-json` to resolve `capio.yaml`, with the same code as the
//! servers (`RuntimeConfiguration` in CAPIO): the defaults, the `CAPIO_*` variables, the file and
//! the `-o` overrides. The monitor does not parse the file itself.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use serde_json::{Map, Value};

use crate::protocol::Endpoint;

/// The name of a workflow when nothing sets it, as in CAPIO.
pub const DEFAULT_WORKFLOW_NAME: &str = "CAPIO";

/// The resolved configuration of a workflow, by dotted key (`capio.control.token`).
#[derive(Clone, Debug, Default)]
pub struct CapioConfig {
    values: Map<String, Value>,
}

impl CapioConfig {
    /// Resolve `file` with `capio_server --print-config-json`.
    pub fn resolve(capio_server: &str, file: Option<&Path>, overrides: &[String]) -> Result<Self> {
        let mut command = Command::new(capio_server);
        command.arg("--print-config-json");
        if let Some(file) = file {
            command.arg(file);
        }
        for value in overrides {
            command.arg("-o").arg(value);
        }
        let output = command.output().with_context(|| {
            format!("cannot run {capio_server}: give its path with --capio-server")
        })?;
        if !output.status.success() {
            bail!(
                "{capio_server} --print-config-json failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }
        Self::from_json(&String::from_utf8_lossy(&output.stdout))
    }

    /// The configuration in the JSON that `--print-config-json` prints. Anything before the JSON
    /// (a line of a logger) is skipped.
    pub fn from_json(text: &str) -> Result<Self> {
        let start = text
            .find('{')
            .context("no JSON object in the configuration")?;
        let values: Map<String, Value> =
            serde_json::from_str(text[start..].trim()).context("the configuration is not JSON")?;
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

    /// The URL of Headscale: of the discovery, or the control URL of the tailnet backend.
    pub fn headscale_url(&self) -> Option<String> {
        let url = self.text("capio.discovery.config.headscale.url");
        let url = if url.is_empty() {
            self.text("capio.backend.config.tailnet.control_url")
        } else {
            url
        };
        Some(url).filter(|url| !url.is_empty())
    }

    /// The API key of Headscale, if any.
    pub fn headscale_api_key(&self) -> Option<String> {
        Some(self.text("capio.discovery.config.headscale.api_key")).filter(|key| !key.is_empty())
    }

    /// The tag of the CAPIO servers in Headscale: the one set, or `tag:` and the workflow name in
    /// lower case, with '-' for what is not a letter or a digit
    /// (`RuntimeConfiguration::getHeadscaleTag` in CAPIO).
    pub fn headscale_tag(&self) -> String {
        let tag = self.text("capio.discovery.config.headscale.tag");
        if !tag.is_empty() {
            return tag;
        }
        let name = self.text("capiocl.workflow_name");
        let name = if name.is_empty() {
            DEFAULT_WORKFLOW_NAME.to_string()
        } else {
            name
        };
        let name: String = name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_lowercase()
                } else {
                    '-'
                }
            })
            .collect();
        format!("tag:{name}")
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

    const PRINTED: &str = r#"{"capio.backend.selected":"tailnet",
        "capio.backend.config.tailnet.control_url":"https://hs.example.org",
        "capio.control.address":"0.0.0.0:7700","capio.control.enabled":true,
        "capio.control.socket":"","capio.control.tailnet_port":7602,
        "capio.control.token":"secret","capio.discovery.config.headscale.api_key":"",
        "capio.discovery.config.headscale.tag":"","capio.discovery.config.headscale.url":"",
        "capiocl.workflow_name":"Demo wf"}"#;

    #[test]
    fn the_settings_of_the_monitor_come_from_the_resolved_configuration() {
        let config = CapioConfig::from_json(&format!("banner line\n{PRINTED}\n")).unwrap();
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
        assert_eq!(config.headscale_api_key(), None);
        assert_eq!(config.headscale_tag(), "tag:demo-wf");
        // the socket is not on this host: only the TCP address is reachable
        assert_eq!(
            config.endpoints(),
            vec![Endpoint::Tcp("127.0.0.1:7700".into())]
        );
    }

    #[test]
    fn the_defaults_are_those_of_capio() {
        let config = CapioConfig::from_json("{}").unwrap();
        assert!(!config.control_enabled());
        assert_eq!(config.workflow_name(), DEFAULT_WORKFLOW_NAME);
        assert_eq!(config.control_address(), None);
        assert_eq!(config.control_token(), None);
        assert!(CapioConfig::from_json("no json").is_err());
    }

    #[test]
    fn the_workflow_name_can_come_from_the_capio_cl_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("workflow.json");
        std::fs::write(&file, r#"{"name":"FromFile"}"#).unwrap();
        let config = CapioConfig::from_json(
            &serde_json::json!({"capiocl.config_path": file.to_str().unwrap()}).to_string(),
        )
        .unwrap();
        assert_eq!(config.workflow_name(), "FromFile");
    }

    #[test]
    fn a_missing_capio_server_is_reported() {
        let error = CapioConfig::resolve("/nonexistent/capio_server", None, &[]).unwrap_err();
        assert!(error.to_string().contains("--capio-server"));
    }
}
