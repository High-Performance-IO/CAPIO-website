//! The configuration of a CAPIO workflow, as its servers resolve it, and where it says that they are.
//!
//! The class of the servers resolves it, `RuntimeConfiguration`: the defaults, the `CAPIO_*`
//! variables, the file and the `-o` overrides. A running server also tells its own (CONFIG).

use std::net::SocketAddrV4;
use std::path::Path;

use anyhow::{Context, Result, bail};
use serde_json::{Map, Value};

use crate::announcements::{self, Announced};
use crate::configuration::RuntimeConfiguration;
use crate::tailnet;

/// The resolved configuration of a workflow, by dotted key (`capio.control.token`).
#[derive(Clone, Debug, Default)]
pub struct CapioConfig {
    values: Map<String, Value>,
}

/// Where the servers of a workflow are.
#[derive(Clone, Debug, PartialEq)]
pub enum Place {
    /// In a tailnet, where they are found.
    Tailnet(tailnet::Settings),
    /// At the addresses of their MTCL backends, which they announce.
    Mtcl(announcements::Settings),
}

impl Place {
    /// Whether `other` leads to the same servers: only the port of a server may be its own.
    pub fn same_servers(&self, other: &Place) -> bool {
        match (self, other) {
            (Place::Mtcl(one), Place::Mtcl(two)) => {
                (&one.announced, &one.token) == (&two.announced, &two.token)
            }
            _ => self == other,
        }
    }

    /// The place that `file` tells of: servers usually start in the directory of their file, so a
    /// relative directory in it is looked for there.
    pub fn beside(mut self, file: &Path) -> Place {
        if let Place::Mtcl(settings) = &mut self
            && let Announced::Files(directory) = &mut settings.announced
            && let Some(parent) = file.parent()
        {
            *directory = parent.join(&directory);
        }
        self
    }
}

impl std::fmt::Display for Place {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Place::Tailnet(settings) => write!(f, "the tailnet of {}", settings.control_url),
            Place::Mtcl(settings) => match &settings.announced {
                Announced::Group(group) => write!(f, "the MTCL servers that {group} tells of"),
                Announced::Files(path) => write!(f, "the MTCL servers in {}", path.display()),
            },
        }
    }
}

impl CapioConfig {
    /// Resolve `file`, if there is one, the variables of this process and the `-o` overrides. The
    /// servers may be on other machines.
    pub fn resolve(file: Option<&Path>, overrides: &[String]) -> Result<Self> {
        let text = match file {
            Some(file) => std::fs::read_to_string(file)
                .with_context(|| format!("cannot read {}", file.display()))?,
            None => String::new(),
        };
        let values = RuntimeConfiguration::elsewhere(&text, overrides)?.values;
        Ok(CapioConfig { values })
    }

    /// Every value, with the secrets.
    pub fn values(&self) -> &Map<String, Value> {
        &self.values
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

    /// Whether it says how the servers reach each other.
    pub fn has_backend(&self) -> bool {
        self.text("capio.backend.selected") != "none"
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

    /// Where a monitor finds the servers: in their tailnet, or where their MTCL backends announce
    /// themselves. A relative directory is looked for where the monitor runs.
    pub fn place(&self) -> Result<Place> {
        if !self.control_enabled() {
            bail!("its control service is off: start it with capio.control.enabled set to true");
        }
        let token = || {
            let token = self.control_token().context(
                "it has no capio.control.token, and its servers do not start without one: choose any \
                 long text, and write it in the configuration of the servers and in this one",
            );
            token.map(Some)
        };
        match self.text("capio.backend.selected").as_str() {
            "tailnet" => Ok(Place::Tailnet(tailnet::Settings {
                control_url: self
                    .headscale_url()
                    .context("it has no capio.backend.config.tailnet.control_url")?,
                auth_key: self.text("capio.backend.config.tailnet.auth_key"),
                tag: self.headscale_tag(),
                port: self.control_tailnet_port(),
                token: token()?,
            })),
            "mtcl" if self.text("capio.backend.config.mtcl.protocol") != "TCP" => {
                bail!("a monitor connects to the MTCL backend only over TCP")
            }
            "mtcl" => Ok(Place::Mtcl(announcements::Settings {
                announced: self.announced()?,
                port: u16::try_from(self.number("capio.backend.config.mtcl.port"))?,
                token: token()?,
            })),
            other => bail!(
                "servers with the backend '{other}' cannot be watched: set capio.backend.selected \
                 to mtcl, also for a single server, or to tailnet"
            ),
        }
    }

    /// Where the servers announce the addresses of their backends.
    fn announced(&self) -> Result<Announced> {
        Ok(match self.text("capio.discovery.selected").as_str() {
            "fs" => Announced::Files(
                self.text("capio.discovery.config.fs.token_directory")
                    .into(),
            ),
            _ => {
                let group = self.text("capio.discovery.config.mcast.address").parse();
                let port = self
                    .number("capio.discovery.config.mcast.port")
                    .try_into()?;
                let group = group.context("capio.discovery.config.mcast.address")?;
                Announced::Group(SocketAddrV4::new(group, port))
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolve(overrides: &[&str]) -> CapioConfig {
        let overrides: Vec<String> = overrides.iter().map(|o| o.to_string()).collect();
        CapioConfig::resolve(None, &overrides).unwrap()
    }

    const ON: [&str; 2] = ["capio.control.enabled=true", "capio.control.token=t"];

    fn place(more: &[&str]) -> Result<Place> {
        resolve(&[&ON[..], more].concat()).place()
    }

    #[test]
    fn the_servers_of_a_tailnet_are_looked_for_there() {
        let place = place(&[
            "capio.backend.selected=tailnet",
            "capio.backend.config.tailnet.control_url=https://hs.example.org",
            "capio.discovery.config.headscale.tag=tag:demo",
        ]);
        let Place::Tailnet(place) = place.unwrap() else {
            panic!("it is in the tailnet");
        };
        assert_eq!(place.control_url, "https://hs.example.org");
        // nobody has to set the port
        assert_eq!((place.tag.as_str(), place.port), ("tag:demo", 7602));
        assert_eq!(place.token.as_deref(), Some("t"));
    }

    #[test]
    fn the_servers_of_mtcl_are_where_they_announce_themselves() {
        let mtcl = "capio.backend.selected=mtcl";
        let port = "capio.backend.config.mtcl.port=3999";
        let Place::Mtcl(found) = place(&[mtcl, port]).unwrap() else {
            panic!("it is MTCL");
        };
        let group = Announced::Group("224.0.0.2:22334".parse().unwrap());
        assert_eq!((found.announced, found.port), (group, 3999));
        assert_eq!(found.token.as_deref(), Some("t"));

        let files = [
            mtcl,
            "capio.discovery.selected=fs",
            "capio.discovery.config.fs.token_directory=/shared/tokens",
        ];
        let Place::Mtcl(found) = place(&files).unwrap() else {
            panic!("it is MTCL");
        };
        assert_eq!(found.announced, Announced::Files("/shared/tokens".into()));

        let same =
            |one: &[&str], two: &[&str]| place(one).unwrap().same_servers(&place(two).unwrap());
        assert!(same(&[mtcl], &[mtcl, port]));
        assert!(!same(&[mtcl], &files));
    }

    #[test]
    fn a_configuration_that_no_monitor_can_use_tells_why() {
        let wrong = |place: Result<Place>| format!("{:#}", place.unwrap_err());
        let mtcl = "capio.backend.selected=mtcl";
        let ucx = "capio.backend.config.mtcl.protocol=UCX";
        assert!(wrong(place(&[mtcl, ucx])).contains("only over TCP"));
        assert!(wrong(place(&[])).contains("backend 'none' cannot be watched"));
        assert!(wrong(resolve(&[mtcl]).place()).contains("control service is off"));
        let tailnet = [
            "capio.backend.selected=tailnet",
            "capio.backend.config.tailnet.control_url=https://hs.example.org",
        ];
        for servers in [&[mtcl][..], &tailnet] {
            let config = resolve(&[&ON[..1], servers].concat());
            assert!(wrong(config.place()).contains("no capio.control.token"));
        }
    }

    #[test]
    fn a_file_is_resolved_with_the_overrides_and_without_the_machine_of_the_servers() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("capio.yaml");
        let text = "capio:\n  root: /only/on/the/servers\n  cache:\n    lines: 20\n";
        std::fs::write(&file, text).unwrap();
        let config = CapioConfig::resolve(Some(&file), &["capio.control.token=t".into()]).unwrap();
        assert_eq!(config.number("capio.cache.lines"), 20);
        assert_eq!(config.control_token().as_deref(), Some("t"));
        assert!(CapioConfig::resolve(Some(Path::new("/no/file")), &[]).is_err());
        assert!(CapioConfig::resolve(None, &["capio.nothing=1".into()]).is_err());
    }
}
