# Control protocol {#capio_control_protocol}

[TOC]

> [!NOTE]
> The control service is in the development version of CAPIO. CAPIO 2.0.0 does not have it.

This page is for those who write a client of the control service of the server. How to turn the service on is in the
[user guide](../user/control.md).

## Messages

Each message is a frame: a 4-byte length in network order, followed by that many bytes. A request is text,
`<code> <target> <arguments>`. The target is `.`, or the node name of the server that reads the request. A reply is a JSON
object, either `{"ok":true,"node":"...","data":...}` or `{"ok":false,"node":"...","error":"..."}`. The codes are in
`capio/common/control.hpp`:

| Code | Request         | Reply                                                                           |
|------|-----------------|---------------------------------------------------------------------------------|
| 0    | `HELLO <token>` | The version of the protocol and of CAPIO                                        |
| 1    | `INFO`          | Backend, discovery, workflow, version, process, uptime, and number of files     |
| 2    | `PEERS`         | The servers known through the backend, and the status of its network (tailnet)  |
| 11   | `CONFIG`        | The resolved configuration of the server, by key, with the secrets hidden       |

The first request of a connection is `HELLO`: `0 . <token>`. If the token is wrong, or another request comes first, the server
replies with an error and closes the connection. A request is at most `CAPIO_CONTROL_MAX_REQUEST_SIZE` bytes, and a longer one
also closes the connection. A server serves at most 32 connections at once.

## Connecting

In the tailnet, a monitor connects to `capio.control.tailnet_port` of a server. Its node has a name that starts with
`CAPIO_MONITOR_HOSTNAME_PREFIX`, which the servers do not connect to.

Over MTCL, a monitor connects to the port of the backend. It sends the handshake of a server, the size of its name (a
`size_t`) and its name, which starts with `CAPIO_CONTROL_MTCL_PREFIX`. Each connection needs a name of its own. Then each
MTCL message is a request or a reply, without the 4-byte length. The server closes the connection if the control service
is off.
