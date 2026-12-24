//! The control protocol of a CAPIO server. The codes of the requests, the version and the limits are
//! the ones of `capio/common/control.hpp`, compiled in from CAPIO (`native/monitor.cpp`).
//!
//! A message is a frame: its length, 4 bytes in network order, then its bytes. A request is the
//! text `<code> <target> <arguments>`, where the target is `.` for the server that reads it, or
//! the node name of another server, to which it relays the request over its backend. A reply is a
//! JSON object: `{"ok":true,"node":...,"data":...}` or `{"ok":false,"node":...,"error":...}`.

use std::collections::BTreeMap;
use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::sync::{LazyLock, mpsc};
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use serde::Deserialize;
use serde_json::Value;

use crate::native;

/// What CAPIO says of the protocol, in the version that is compiled in.
#[derive(Debug, Deserialize)]
pub struct Protocol {
    /// Its version.
    pub protocol: i64,
    /// The target of a request for the server that reads it.
    #[serde(rename = "self")]
    pub own: String,
    /// The largest reply accepted, as the server writes at most this much.
    pub max_frame_size: u32,
    /// How the name of a monitor in the tailnet starts.
    pub monitor_prefix: String,
    /// The code of each request, by its name.
    requests: BTreeMap<String, usize>,
}

pub static PROTOCOL: LazyLock<Protocol> = LazyLock::new(|| {
    let read = native::control().and_then(|text| Ok(serde_json::from_value(text)?));
    read.expect("the control protocol of CAPIO")
});

/// A control request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    Hello,
    Info,
    Peers,
    Clients,
    Files,
    Waiters,
    Ping,
    Probe,
    Commit,
    Release,
    History,
    Config,
    Read,
}

impl Request {
    /// Every request.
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
            return Request::ALL.iter().copied().find(|r| r.code() == code);
        }
        Request::ALL
            .iter()
            .copied()
            .find(|request| request.name().eq_ignore_ascii_case(name))
    }

    /// The code that the server knows the request by.
    pub fn code(self) -> usize {
        PROTOCOL.requests[self.name()]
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
    /// A machine of the tailnet, by its name, and the port there.
    Tailnet(String, u16),
    /// The `host:port` of the MTCL backend of a server.
    Mtcl(String),
}

impl Endpoint {
    /// `host:port`, or `mtcl:host:port`.
    pub fn parse(text: &str) -> Result<Endpoint> {
        let address = text.strip_prefix("mtcl:").unwrap_or(text);
        match address.rsplit_once(':') {
            // MTCL takes no IPv6 address
            Some((host, port))
                if !host.is_empty() && !host.contains(':') && port.parse::<u16>().is_ok() =>
            {
                Ok(Endpoint::Mtcl(address.to_string()))
            }
            _ => bail!("{text} is not where a server listens: give host:port"),
        }
    }
}

impl std::fmt::Display for Endpoint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Endpoint::Tailnet(host, port) => write!(f, "tailnet:{host}:{port}"),
            Endpoint::Mtcl(address) => write!(f, "mtcl:{address}"),
        }
    }
}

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
    let target = if target.is_empty() {
        &PROTOCOL.own
    } else {
        target
    };
    if args.is_empty() {
        format!("{} {}", request.code(), target)
    } else {
        format!("{} {} {}", request.code(), target, args)
    }
}

/// What `connect` returns, if it takes at most `timeout`.
fn in_time(
    timeout: Duration,
    connect: impl FnOnce() -> Option<UnixStream> + Send + 'static,
) -> io::Result<UnixStream> {
    let (sender, connection) = mpsc::channel();
    // it may wait for long for a machine that is off: then the thread is left behind
    thread::spawn(move || sender.send(connect()));
    match connection.recv_timeout(timeout) {
        Ok(Some(stream)) => Ok(stream),
        Ok(None) => Err(io::Error::new(
            io::ErrorKind::ConnectionRefused,
            "no CAPIO server that lets monitors in answers there",
        )),
        Err(_) => Err(io::ErrorKind::TimedOut.into()),
    }
}

/// A connection to the control service of a server.
pub struct Client {
    stream: UnixStream,
    /// The node name of the server, from its INFO.
    pub node: String,
    /// The CAPIO version of the server.
    pub version: String,
}

impl Client {
    /// Connect to `endpoint`, in at most `timeout`, and send HELLO with `token`.
    pub fn connect(endpoint: &Endpoint, token: Option<&str>, timeout: Duration) -> Result<Client> {
        let (to, port) = match endpoint.clone() {
            Endpoint::Tailnet(host, port) => (host, Some(port)),
            Endpoint::Mtcl(address) => (address, None),
        };
        let stream = in_time(timeout, move || match port {
            Some(port) => native::dial(&to, port),
            None => native::connect_mtcl(&to),
        });
        let stream = stream.with_context(|| format!("cannot connect to {endpoint}"))?;
        stream.set_read_timeout(Some(timeout))?;
        let mut client = Client {
            stream,
            node: String::new(),
            version: String::new(),
        };
        let hello = client.request(Request::Hello, "", token.unwrap_or(""));
        let closed = |error: &anyhow::Error| {
            let cause = error.downcast_ref::<io::Error>();
            cause.is_some_and(|error| error.kind() == io::ErrorKind::UnexpectedEof)
        };
        let hello = hello.map_err(|error| match closed(&error) {
            true => error.context("it lets no monitor in: is capio.control.enabled true there?"),
            false => error,
        })?;
        let (theirs, ours) = (hello["protocol"].as_i64().unwrap_or(0), PROTOCOL.protocol);
        if theirs != ours {
            bail!("the server speaks version {theirs} of the protocol, this monitor {ours}");
        }
        let reply = client.reply(Request::Info, "", "")?;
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
        let frame = read_frame(&mut self.stream, PROTOCOL.max_frame_size)?;
        serde_json::from_slice(&frame).context("the reply is not JSON")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_requests_are_those_of_capio() {
        assert_eq!(PROTOCOL.requests.len(), Request::ALL.len());
        for request in Request::ALL {
            let code = request.code();
            assert_eq!(Request::parse(&code.to_string()), Some(request));
            assert_eq!(
                Request::parse(&request.name().to_lowercase()),
                Some(request)
            );
        }
        assert_eq!(Request::parse("99"), None);
        let info = Request::Info.code();
        assert_eq!(request_text(Request::Info, "", ""), format!("{info} ."));
        assert_eq!(
            request_text(Request::Info, "b", "x y"),
            format!("{info} b x y")
        );
    }

    #[test]
    fn an_endpoint_is_a_host_and_a_port() {
        let at = |text: &str| Endpoint::parse(text).unwrap().to_string();
        assert_eq!(at("node1:3456"), "mtcl:node1:3456");
        assert_eq!(at("mtcl:10.0.0.1:3456"), "mtcl:10.0.0.1:3456");
        for wrong in [
            "node1",
            "[::1]:3456",
            "/tmp/a.sock",
            "unix:/tmp/a.sock",
            ":1",
            "a:b",
        ] {
            assert!(Endpoint::parse(wrong).is_err(), "{wrong}");
        }
    }
}
