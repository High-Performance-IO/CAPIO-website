//! The control protocol of a CAPIO server (`capio/common/control.hpp` in CAPIO).
//!
//! A message is a frame: its length, 4 bytes in network order, then its bytes. A request is the
//! text `<code> <target> <arguments>`, where the target is `.` for the server that reads it, or
//! the node name of another server, to which it relays the request over its backend. A reply is a
//! JSON object: `{"ok":true,"node":...,"data":...}` or `{"ok":false,"node":...,"error":...}`.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use serde::Deserialize;
use serde_json::Value;

/// The version of the protocol this monitor speaks.
pub const PROTOCOL_VERSION: i64 = 1;

/// The target of a request for the server that reads it.
pub const SELF: &str = ".";

/// The largest reply accepted, as the server writes at most this much.
pub const MAX_FRAME_SIZE: u32 = 64 * 1024 * 1024;

/// A control request, with the code the server knows it by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    Hello = 0,
    Info = 1,
    Peers = 2,
    Clients = 3,
    Files = 4,
    Waiters = 5,
    Ping = 6,
    Probe = 7,
    Commit = 8,
    Release = 9,
    History = 10,
    Config = 11,
    Read = 12,
}

impl Request {
    /// Every request, in the order of their codes.
    pub const ALL: [Request; 13] = [
        Request::Hello,
        Request::Info,
        Request::Peers,
        Request::Clients,
        Request::Files,
        Request::Waiters,
        Request::Ping,
        Request::Probe,
        Request::Commit,
        Request::Release,
        Request::History,
        Request::Config,
        Request::Read,
    ];

    /// The name of the request, as the console and the CLI take it.
    pub fn name(self) -> &'static str {
        match self {
            Request::Hello => "HELLO",
            Request::Info => "INFO",
            Request::Peers => "PEERS",
            Request::Clients => "CLIENTS",
            Request::Files => "FILES",
            Request::Waiters => "WAITERS",
            Request::Ping => "PING",
            Request::Probe => "PROBE",
            Request::Commit => "COMMIT",
            Request::Release => "RELEASE",
            Request::History => "HISTORY",
            Request::Config => "CONFIG",
            Request::Read => "READ",
        }
    }

    /// The request named `name` (any case), or whose code is `name`.
    pub fn parse(name: &str) -> Option<Request> {
        if let Ok(code) = name.parse::<usize>() {
            return Request::ALL.get(code).copied();
        }
        Request::ALL
            .iter()
            .copied()
            .find(|request| request.name().eq_ignore_ascii_case(name))
    }

    /// Whether the request changes the state of the server.
    pub fn changes_state(self) -> bool {
        matches!(self, Request::Commit | Request::Release)
    }
}

/// The reply of a server.
#[derive(Clone, Debug, Deserialize)]
pub struct Reply {
    pub ok: bool,
    #[serde(default)]
    pub node: String,
    #[serde(default)]
    pub data: Value,
    #[serde(default)]
    pub error: Option<String>,
}

impl Reply {
    /// The data of a reply that succeeded, or its error.
    pub fn into_data(self) -> Result<Value> {
        if self.ok {
            Ok(self.data)
        } else {
            Err(anyhow!(
                "{}{}",
                if self.node.is_empty() {
                    String::new()
                } else {
                    format!("{}: ", self.node)
                },
                self.error.unwrap_or_else(|| "request failed".into())
            ))
        }
    }
}

/// Where a server listens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Endpoint {
    /// Its Unix socket.
    Unix(PathBuf),
    /// Its TCP listener, or its listener in the tailnet when this host is in the tailnet.
    Tcp(String),
}

impl Endpoint {
    /// `unix:/path`, a path, or `host:port`.
    pub fn parse(text: &str) -> Endpoint {
        if let Some(path) = text.strip_prefix("unix:") {
            Endpoint::Unix(PathBuf::from(path))
        } else if text.starts_with('/') || text.starts_with('.') {
            Endpoint::Unix(PathBuf::from(text))
        } else {
            Endpoint::Tcp(text.strip_prefix("tcp:").unwrap_or(text).to_string())
        }
    }

    /// Whether the server asks this endpoint for the token in any case.
    pub fn is_network(&self) -> bool {
        matches!(self, Endpoint::Tcp(_))
    }
}

impl std::fmt::Display for Endpoint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Endpoint::Unix(path) => write!(f, "unix:{}", path.display()),
            Endpoint::Tcp(address) => write!(f, "tcp:{address}"),
        }
    }
}

/// Something frames are read from and written to.
pub trait Stream: Read + Write + Send {}
impl<T: Read + Write + Send> Stream for T {}

/// Write one frame.
pub fn write_frame(stream: &mut dyn Write, frame: &[u8]) -> Result<()> {
    let length = u32::try_from(frame.len()).context("frame too large")?;
    stream.write_all(&length.to_be_bytes())?;
    stream.write_all(frame)?;
    stream.flush()?;
    Ok(())
}

/// Read one frame, of at most `max_size` bytes.
pub fn read_frame(stream: &mut dyn Read, max_size: u32) -> Result<Vec<u8>> {
    let mut length = [0u8; 4];
    stream
        .read_exact(&mut length)
        .context("the server closed the connection")?;
    let length = u32::from_be_bytes(length);
    if length > max_size {
        bail!("frame of {length} bytes, more than {max_size}");
    }
    let mut frame = vec![0u8; length as usize];
    stream.read_exact(&mut frame)?;
    Ok(frame)
}

/// The text of a request: `<code> <target> <arguments>`.
pub fn request_text(request: Request, target: &str, args: &str) -> String {
    let target = if target.is_empty() { SELF } else { target };
    if args.is_empty() {
        format!("{} {}", request as usize, target)
    } else {
        format!("{} {} {}", request as usize, target, args)
    }
}

/// Connect to the first of the addresses of `address` that answers, each in at most `timeout`.
fn connect_tcp(address: &str, timeout: Duration) -> std::io::Result<TcpStream> {
    let mut failure = std::io::Error::other("it has no address");
    for address in address.to_socket_addrs()? {
        match TcpStream::connect_timeout(&address, timeout) {
            Ok(stream) => return Ok(stream),
            Err(error) => failure = error,
        }
    }
    Err(failure)
}

/// A connection to the control service of a server.
pub struct Client {
    stream: Box<dyn Stream>,
    /// The node name of the server, from its INFO.
    pub node: String,
    /// The CAPIO version of the server.
    pub version: String,
}

impl Client {
    /// Connect to `endpoint`, and send HELLO with `token` when the server asks for it.
    pub fn connect(endpoint: &Endpoint, token: Option<&str>, timeout: Duration) -> Result<Client> {
        let stream: Box<dyn Stream> = match endpoint {
            Endpoint::Unix(path) => {
                let stream = UnixStream::connect(path)
                    .with_context(|| format!("cannot connect to {}", path.display()))?;
                stream.set_read_timeout(Some(timeout))?;
                Box::new(stream)
            }
            Endpoint::Tcp(address) => {
                let stream = connect_tcp(address, timeout)
                    .with_context(|| format!("cannot connect to {address}"))?;
                stream.set_read_timeout(Some(timeout))?;
                stream.set_nodelay(true)?;
                Box::new(stream)
            }
        };
        Client::over(stream, token, endpoint.is_network())
    }

    /// A client over `stream`: for the tests, and for any other transport.
    pub fn over(stream: Box<dyn Stream>, token: Option<&str>, network: bool) -> Result<Client> {
        let mut client = Client {
            stream,
            node: String::new(),
            version: String::new(),
        };
        if token.is_some() || network {
            let hello = client.request(Request::Hello, SELF, token.unwrap_or(""))?;
            let protocol = hello["protocol"].as_i64().unwrap_or(0);
            if protocol != PROTOCOL_VERSION {
                bail!(
                    "the server speaks version {protocol} of the protocol, this monitor {PROTOCOL_VERSION}"
                );
            }
        }
        let reply = client.reply(Request::Info, SELF, "")?;
        client.node = reply.node.clone();
        let info = reply.into_data()?;
        client.version = info["version"].as_str().unwrap_or_default().to_string();
        Ok(client)
    }

    /// Send a request and return the data of its reply.
    pub fn request(&mut self, request: Request, target: &str, args: &str) -> Result<Value> {
        self.reply(request, target, args)?.into_data()
    }

    /// Send a request and return its reply, whether it succeeded or not.
    pub fn reply(&mut self, request: Request, target: &str, args: &str) -> Result<Reply> {
        let text = request_text(request, target, args);
        write_frame(&mut self.stream, text.as_bytes())?;
        let frame = read_frame(&mut self.stream, MAX_FRAME_SIZE)?;
        serde_json::from_slice(&frame).context("the reply is not JSON")
    }
}
