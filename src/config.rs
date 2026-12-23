//! The configuration of a CAPIO workflow, as its servers resolve it.
//!
//! The class of the server that resolves it is compiled in (`RuntimeConfiguration`, see `native/`):
//! the defaults, the `CAPIO_*` variables, the file and the `-o` overrides. A running server also
//! tells its own (CONFIG).

use std::path::Path;

use anyhow::{Result, bail};
use serde_json::{Map, Value};

use crate::native;
use crate::protocol::Endpoint;
use crate::tailnet::Settings;

/// The resolved configuration of a workflow, by dotted key (`capio.control.token`).
#[derive(Clone, Debug, Default)]
pub struct CapioConfig {
    values: Map<String, Value>,
}

/// Where the servers of a workflow are.
#[derive(Clone, Debug, PartialEq)]
pub enum Place {
    /// In a tailnet, where they are found.
    Tailnet(Settings),
    /// At an address, with a token.
    Address(Endpoint, Option<String>),
}

impl std::fmt::Display for Place {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Place::Tailnet(settings) => write!(f, "the tailnet of {}", settings.control_url),
            Place::Address(endpoint, _) => write!(f, "{endpoint}"),
        }
    }
}

impl CapioConfig {
    /// Resolve `file` as a server does.
    pub fn resolve(file: Option<&Path>, overrides: &[String]) -> Result<Self> {
        Ok(Self::from_reply(native::resolve(file, overrides)?))
    }

    /// The configuration in a JSON object, such as the reply of a server to CONFIG, which hides its
    /// secrets.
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

    /// Where a monitor reaches the servers: in their tailnet, or at the port of their MTCL backend on
    /// this machine.
    pub fn place(&self) -> Result<Place> {
        if !self.control_enabled() {
            bail!(
                "its control service is off: set capio.control.enabled to true in it, and start \
                 the servers again"
            );
        }
        let token = self.control_token();
        let port = self.control_tailnet_port();
        let in_tailnet = self.text("capio.backend.selected") == "tailnet";
        if let Some(control_url) = self.headscale_url()
            && in_tailnet
            && port != 0
        {
            return Ok(Place::Tailnet(Settings {
                control_url,
                auth_key: self.text("capio.backend.config.tailnet.auth_key"),
                tag: self.headscale_tag(),
                port,
                token,
            }));
        }
        match self.text("capio.backend.selected").as_str() {
            "tailnet" => bail!(
                "its servers do not let a monitor in: set capio.control.tailnet_port and \
                 capio.control.token in it, and start them again"
            ),
            "mtcl" if self.text("capio.backend.config.mtcl.protocol") != "TCP" => {
                bail!("a monitor connects to the MTCL backend only over TCP")
            }
            // a server listens on every address of its machine
            "mtcl" => {
                let port = self.number("capio.backend.config.mtcl.port");
                Ok(Place::Address(
                    Endpoint::Mtcl(format!("127.0.0.1:{port}")),
                    token,
                ))
            }
            other => bail!(
                "servers with the backend '{other}' cannot be watched: set capio.backend.selected \
                 to mtcl, also for a single server, or to tailnet"
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TAILNET: [&str; 6] = [
        "capio.backend.selected=tailnet",
        "capio.backend.config.tailnet.control_url=https://hs.example.org",
        "capio.discovery.config.headscale.tag=tag:demo",
        "capio.control.enabled=true",
        "capio.control.tailnet_port=7602",
        "capio.control.token=secret",
    ];

    fn resolve(overrides: &[&str]) -> CapioConfig {
        let overrides: Vec<String> = overrides.iter().map(|o| o.to_string()).collect();
        CapioConfig::resolve(None, &overrides).unwrap()
    }

    #[test]
    fn the_servers_of_a_tailnet_are_looked_for_there() {
        let Place::Tailnet(place) = resolve(&TAILNET).place().unwrap() else {
            panic!("it is in the tailnet");
        };
        assert_eq!(place.control_url, "https://hs.example.org");
        assert_eq!((place.tag.as_str(), place.port), ("tag:demo", 7602));
        assert_eq!(place.token.as_deref(), Some("secret"));
    }

    #[test]
    fn the_servers_of_mtcl_are_at_the_port_of_the_backend() {
        let on = ["capio.control.enabled=true", "capio.control.token=t"];
        let place = |more: &[&str]| resolve(&[&on[..], more].concat()).place();
        let mtcl = "capio.backend.selected=mtcl";
        let port = "capio.backend.config.mtcl.port=3999";
        let found = place(&[mtcl, port]).unwrap();
        let expected = Endpoint::Mtcl("127.0.0.1:3999".into());
        assert_eq!(found, Place::Address(expected, Some("t".into())));
        let wrong = |place: Result<Place>| place.unwrap_err().to_string();
        let ucx = "capio.backend.config.mtcl.protocol=UCX";
        assert!(wrong(place(&[mtcl, ucx])).contains("only over TCP"));
        assert!(wrong(place(&[])).contains("backend 'none' cannot be watched"));
        assert!(wrong(resolve(&TAILNET[..4]).place()).contains("capio.control.tailnet_port"));
        assert!(wrong(CapioConfig::default().place()).contains("control service is off"));
    }

    #[test]
    fn a_file_is_resolved_without_the_machine_of_the_servers() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("capio.yaml");
        let text = "capio:\n  root: /only/on/the/servers\n  backend: {selected: mtcl}\n  control:\n    enabled: true\n";
        std::fs::write(&file, text).unwrap();
        let config = CapioConfig::resolve(Some(&file), &["capio.control.token=t".into()]).unwrap();
        assert!(config.place().unwrap().to_string().starts_with("mtcl:"));
        assert_eq!(config.control_token().as_deref(), Some("t"));
        assert!(CapioConfig::resolve(Some(Path::new("/no/file")), &[]).is_err());
        assert!(CapioConfig::resolve(None, &["capio.nothing=1".into()]).is_err());
    }
}
