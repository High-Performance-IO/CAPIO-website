//! The servers with the MTCL backend, found as they find each other: each one announces the address
//! of its backend, to a multicast group or in a file of a directory that all of them share.

use std::collections::BTreeMap;
use std::io;
use std::net::{Ipv4Addr, SocketAddrV4, ToSocketAddrs, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use socket2::{Domain, Protocol, Socket, Type};

use crate::protocol::Endpoint;

/// How long a server counts after it was heard last.
const KEPT: Duration = Duration::from_secs(60);
/// How long a listener waits before it looks whether it is to end.
const WAKE: Duration = Duration::from_millis(500);

/// Where the servers announce themselves.
#[derive(Clone, Debug, PartialEq)]
pub enum Announced {
    /// To this multicast group.
    Group(SocketAddrV4),
    /// In the files of this directory.
    Files(PathBuf),
}

/// Servers with the MTCL backend.
#[derive(Clone, PartialEq)]
pub struct Settings {
    pub announced: Announced,
    /// The port of the backend, for a server on this machine that is not heard.
    pub port: u16,
    pub token: Option<String>,
}

impl std::fmt::Debug for Settings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Settings")
            .field("announced", &self.announced)
            .field("port", &self.port)
            .finish_non_exhaustive()
    }
}

/// Each announcement, the server it tells of, and when it was last heard.
type Heard = Arc<Mutex<BTreeMap<String, (Endpoint, Instant)>>>;

/// Hears the servers until it is dropped.
pub struct Listener {
    pub settings: Settings,
    heard: Heard,
    ended: Arc<AtomicBool>,
}

impl Listener {
    pub fn start(settings: &Settings) -> Result<Listener> {
        let listener = Listener {
            settings: settings.clone(),
            heard: Heard::default(),
            ended: Arc::default(),
        };
        if let Announced::Group(group) = settings.announced {
            let socket = join(group).with_context(|| format!("cannot listen to {group}"))?;
            let (heard, ended) = (listener.heard.clone(), listener.ended.clone());
            thread::spawn(move || hear(&socket, &heard, &ended));
        }
        Ok(listener)
    }

    /// The servers that are known now. Until one is heard, the one that may be on this machine.
    pub fn servers(&self) -> Result<Vec<Endpoint>> {
        let mut servers: Vec<Endpoint> = match &self.settings.announced {
            Announced::Files(directory) => in_files(directory)
                .with_context(|| format!("cannot read {}", directory.display()))?,
            Announced::Group(_) => {
                let mut heard = self.heard.lock().unwrap_or_else(PoisonError::into_inner);
                heard.retain(|_, (_, last)| last.elapsed() < KEPT);
                heard.values().map(|(server, _)| server.clone()).collect()
            }
        };
        servers.dedup();
        if servers.is_empty() {
            let port = self.settings.port;
            servers.push(Endpoint::Mtcl(format!("127.0.0.1:{port}")));
        }
        Ok(servers)
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.ended.store(true, Ordering::Relaxed);
    }
}

/// A socket that receives what is sent to `group`, together with the servers of this machine.
fn join(group: SocketAddrV4) -> io::Result<UdpSocket> {
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    socket.set_reuse_address(true)?;
    // the group itself: other groups may use the same port
    socket.bind(&group.into())?;
    socket.join_multicast_v4(group.ip(), &Ipv4Addr::UNSPECIFIED)?;
    socket.set_read_timeout(Some(WAKE))?;
    Ok(socket.into())
}

fn hear(socket: &UdpSocket, heard: &Heard, ended: &AtomicBool) {
    let mut buffer = [0u8; 1024];
    while !ended.load(Ordering::Relaxed) {
        let Ok((length, from)) = socket.recv_from(&mut buffer) else {
            continue;
        };
        let Ok(text) = std::str::from_utf8(&buffer[..length]) else {
            continue;
        };
        let lock = || heard.lock().unwrap_or_else(PoisonError::into_inner);
        // a machine whose name is not known here is reached where the message came from
        let key = format!("{from} {text}");
        if let Some((_, last)) = lock().get_mut(&key) {
            *last = Instant::now();
            continue;
        }
        let Some((host, port)) = address(text) else {
            continue;
        };
        let known = (host, port).to_socket_addrs().is_ok();
        let host = if known { host } else { &from.ip().to_string() };
        let server = Endpoint::Mtcl(format!("{host}:{port}"));
        lock().insert(key, (server, Instant::now()));
    }
}

/// The host and the port in an announcement: `TCP:host:port`, or `TCP:address:port|name`.
fn address(text: &str) -> Option<(&str, u16)> {
    let text = text.trim();
    let address = text.split_once('|').map_or(text, |(address, _)| address);
    let (host, port) = address.strip_prefix("TCP:")?.rsplit_once(':')?;
    let host = Some(host).filter(|host| !host.is_empty() && !host.contains(':'));
    Some((host?, port.parse().ok()?))
}

/// The servers announced in the files of `directory`, `<name>.capio`. There is none before the
/// first server starts.
fn in_files(directory: &Path) -> io::Result<Vec<Endpoint>> {
    let entries = match std::fs::read_dir(directory) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries?,
    };
    let mut servers = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.') || !name.ends_with(".capio") {
            continue; // the hidden ones are still being written
        }
        let text = std::fs::read_to_string(entry.path()).unwrap_or_default();
        if let Some((host, port)) = address(&text) {
            servers.push(Endpoint::Mtcl(format!("{host}:{port}")));
        }
    }
    servers.sort_by_key(Endpoint::to_string);
    Ok(servers)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listener(announced: Announced) -> Listener {
        let settings = Settings {
            announced,
            port: 7600,
            token: Some("secret".into()),
        };
        assert!(!format!("{settings:?}").contains("secret"));
        Listener::start(&settings).unwrap()
    }

    fn found(listener: &Listener) -> Vec<String> {
        let servers = listener.servers().unwrap();
        servers.iter().map(Endpoint::to_string).collect()
    }

    #[test]
    fn an_announcement_is_the_address_of_a_backend() {
        assert_eq!(address("TCP:node1:7600"), Some(("node1", 7600)));
        assert_eq!(address("TCP:10.0.0.1:7600|n1\n"), Some(("10.0.0.1", 7600)));
        for wrong in ["", "node1:7600", "UCX:a:1", "TCP:a", "TCP::1", "TCP:a:x"] {
            assert_eq!(address(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn the_servers_are_read_from_the_files_that_they_share() {
        let dir = tempfile::tempdir().unwrap();
        let listener = listener(Announced::Files(dir.path().join("tokens")));
        assert_eq!(found(&listener), ["mtcl:127.0.0.1:7600"]); // no server started yet
        std::fs::create_dir(dir.path().join("tokens")).unwrap();
        for (name, text) in [
            ("b.capio", "TCP:b:7600"),
            ("a.capio", "TCP:10.0.0.1:7601|a"),
            (".c.capio.tmp", "TCP:c:7600"),
            ("d.capio", ""),
        ] {
            std::fs::write(dir.path().join("tokens").join(name), text).unwrap();
        }
        assert_eq!(found(&listener), ["mtcl:10.0.0.1:7601", "mtcl:b:7600"]);
    }

    #[test]
    fn a_server_is_heard_when_it_announces_itself() {
        // an own port, so that no server of this machine is heard
        let group = SocketAddrV4::new(Ipv4Addr::new(224, 0, 0, 2), 22999);
        let Ok(_) = join(group) else {
            return; // a machine without a network
        };
        let listener = listener(Announced::Group(group));
        let sender = UdpSocket::bind("0.0.0.0:0").unwrap();
        for _ in 0..50 {
            for text in [
                "TCP:127.0.0.1:7611|a",
                "not a server",
                "TCP:no.such.host.invalid:7612",
            ] {
                if sender.send_to(text.as_bytes(), group).is_err() {
                    return; // no route for multicast, as on the macOS runners of GitHub
                }
            }
            if found(&listener).len() == 2 {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        let found = found(&listener);
        assert!(found.contains(&"mtcl:127.0.0.1:7611".into()), "{found:?}");
        // the name is not known here: the address of the sender is used
        let other = found.iter().find(|server| server.ends_with(":7612"));
        assert!(!other.unwrap().contains("invalid"), "{found:?}");
    }
}
