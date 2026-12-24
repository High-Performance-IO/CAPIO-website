# Control protocol {#capio_control_protocol}

[TOC]

> [!NOTE]
> The control service is in the development version of CAPIO. CAPIO 2.0.0 does not have it.

This page is for those who write a client of the control service of the server. How to turn the service on is in the
[user guide](../user/control.md).

## Messages

Each message is a frame: a 4-byte length in network order, followed by that many bytes. A request is text,
`<code> <target> <arguments>`. The target is `.` for the server that reads the
request, or the node name of another server, to which it [relays](#capio_control_relay) the request. A reply is a JSON
object, either `{"ok":true,"node":"...","data":...}` or `{"ok":false,"node":"...","error":"..."}`. The codes are in
`capio/common/control.hpp`:

| Code | Request         | Reply                                                                           |
|------|-----------------|---------------------------------------------------------------------------------|
| 0    | `HELLO <token>` | The version of the protocol and of CAPIO                                        |
| 1    | `INFO`          | Backend, discovery, workflow, version, process, uptime, and number of files     |
| 2    | `PEERS`         | The servers known through the backend, and the status of its network (tailnet)  |
| 6    | `PING [<node> [<rounds>]]`  | The minimum, median, average and maximum time of some requests to another server and back (5, at most 100), in microseconds |
| 7    | `PROBE <node> [<bytes>]`    | The bandwidth to another server, in Mbit/s, measured with 4 MiB, or with `<bytes>`, at most 64 MiB |
| 11   | `CONFIG`        | The resolved configuration of the server, by key, with the secrets hidden       |

The first request of a connection is `HELLO`: `0 . <token>`. If the token is wrong, or another request comes first, the server
replies with an error and closes the connection. A request is at most `CAPIO_CONTROL_MAX_REQUEST_SIZE` bytes, and a longer one
also closes the connection. A server serves at most 32 connections at once.

## Requests for other servers {#capio_control_relay}

A server sends a request for another one over its backend, and returns the reply as it is. So a monitor that reaches one
server reaches all those that this one is connected to. `PEERS` lists them.

- If the other server does not answer within `capio.control.relay_timeout_ms`, the reply is an error. A `PROBE` waits 1 ms
  more for each KiB. Only the connection that made the request waits.
- A server whose control service is off replies with an error that tells so.
- The other server does not ask for its token: the servers of a workflow trust each other.
- While a server receives a `PROBE`, it does not serve the other servers.

## Connecting

In the tailnet, a monitor connects to `capio.control.tailnet_port` of a server. Its node has a name that starts with
`CAPIO_MONITOR_HOSTNAME_PREFIX`, which the servers do not connect to.

Over MTCL, a monitor connects to the port of the backend. It sends the handshake of a server, the size of its name (a
`size_t`) and its name, which starts with `CAPIO_CONTROL_MTCL_PREFIX`. Each connection needs a name of its own. Then each
MTCL message is a request or a reply, without the 4-byte length. The server closes the connection if the control service
is off.
