# Control protocol {#capio_control_protocol}

[TOC]

> [!NOTE]
> The control service is in the development version of CAPIO. CAPIO 2.0.0 does not have it.

This page is for those who write a client of the control service of the server. How to turn the service on is in the
[user guide](../user/control.md).

## Messages

Each message is a frame: a 4-byte length in network order, followed by that many bytes. A request is text,
`<code> <target> <arguments>`. The target is `.` for the server that reads the request, or the node name of another
server. A path is the last argument, so it may hold spaces. A reply is a JSON object, either
`{"ok":true,"node":"...","data":...}` or `{"ok":false,"node":"...","error":"..."}`. The codes are in
`capio/common/control.hpp`:

| Code | Request             | What it does                                                                         |
|------|---------------------|--------------------------------------------------------------------------------------|
| 0    | `HELLO <token>`     | The first request when a token is needed: the protocol version and the CAPIO version |
| 1    | `INFO`              | Node, backend, discovery, workflow, version, uptime, counts of clients and files     |
| 2    | `PEERS`             | The servers known through the backend, and the status of its network (tailnet)      |
| 3    | `CLIENTS`           | Thread, process, app, variant, kind of client and produced files of each client      |
| 4    | `FILES [prefix]`    | The files held in memory, with size, commit, home and open descriptors; FS files     |
| 5    | `WAITERS`           | The threads that wait or work, their client, how long, whether they can be released |
| 6    | `PING [node [n]]`   | `n` round trips to `node` over the backend: min, median, average and max in µs     |
| 7    | `PROBE [node bytes]`| Sends `bytes` to `node` over the backend and measures the bandwidth in Mbit/s      |
| 8    | `COMMIT <path>`     | Commits the file, which wakes the threads waiting for its commit or its data         |
| 9    | `RELEASE <id>`      | Answers the client of waiter `id` now; what the waiter answers later is dropped      |
| 10   | `HISTORY`           | The clients that connected (last 4096), with what they are and when they left       |
| 11   | `CONFIG`            | The resolved configuration of the server, by key, with the secrets hidden            |
| 12   | `READ <offset> <n> <path>` | Up to `n` bytes of a file from `offset`, 64 KiB at most: those that are there |

`READ` returns the bytes that the server holds when it is asked, as hexadecimal pieces with their offsets, and never
waits: a range that was not written yet, or that only another server holds, is not among the pieces. Ask the home of a
file (in `FILES`) to see all of it.

A request for another server is relayed over the backend, as a `CAPIO_SERVER_REQUEST_CONTROL` request, and answered with
`CAPIO_SERVER_REQUEST_CONTROL_REPLY`. With the `tailnet` backend, `PEERS` also returns the Tailscale status of the node.

## Kind of a client

The kind of a client comes from its handshake: `posix-memory` (`libcapio_posix.so`), `posix-fs`
(`libcapio_posix_fs.so`), `libcapio` or `pycapio`. A library that embeds the client defines `CAPIO_CLIENT_KIND` with
its own name when it builds it, and any name of letters, digits, `.`, `_` and `-` is accepted. A client of an older
release sends no kind, and is reported by its variant only.
