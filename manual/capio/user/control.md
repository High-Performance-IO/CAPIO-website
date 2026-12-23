# Control service and monitoring {#capio_control}

[TOC]

> [!NOTE]
> The control service is in the development version of CAPIO. CAPIO 2.0.0 does not have it.

A CAPIO server can run a control service, which a monitor connects to in order to watch and steer the server. The
monitor is part of [capio-tools](https://github.com/High-Performance-IO/capio-tools), a web page: see
[Monitor](https://github.com/High-Performance-IO/capio-tools/blob/master/docs/monitor.md). Through any one server, it
shows the topology of the workflow, the apps connected to each server, the files each server holds, the threads waiting
for something, and the latency and bandwidth between servers. It can show the contents of a file, commit it, or release
a waiting app.

The service is off by default. A server without it opens no socket, starts no thread and keeps no history of its
clients.

## Turning it on

```yaml
capio:
  control:
    enabled: true
    socket: ""           # default: /tmp/capio_control_<workflow name>.sock
    address: ""          # e.g. 0.0.0.0:7700, also listens over TCP
    tailnet_port: 0      # e.g. 7602, also listens inside the tailnet ('tailnet' backend)
    token: ""            # or CAPIO_CONTROL_TOKEN
    relay_timeout_ms: 5000
```

The Unix socket is readable only by the user who runs the server. The token (`capio.control.token`, or the
`CAPIO_CONTROL_TOKEN` variable) is required as soon as the service listens over TCP or inside the tailnet: a server
refuses to start without one. When a token is set, the socket asks for it too.

The servers of a workflow usually share one configuration file, so they all turn the service on. A request relayed to a
server that has the service off gets the answer that the service is not enabled.

## Every backend

A monitor connects to one server. That server relays each request meant for another server over its own backend (`mtcl`,
`mpi`, `tailnet`, ...) and returns the reply. This way a monitor sees the whole workflow wherever it can reach a single
server, with any backend.

With the `tailnet` backend, `tailnet_port` also makes each server listen inside the tailnet, so a monitor on another
node of the tailnet can reach every server directly. The monitor then also shows whether each link is direct or relayed.

## Releasing a waiting app

The monitor can release an app that waits. This is a debugging tool. The server answers the app as it does when it has
nothing to wait for. An `open` of a file that nobody creates fails with `ENOENT`, a `stat` of a file nobody commits
fails with `ENOENT`, a `read` ends at the current offset (end of file), and a thread created by `clone` continues.
Waiters that answer another server, or a request with no such answer, cannot be released: a commit of their file wakes
them instead. The released waiter keeps running. When it wakes, its reply is dropped, but whatever else it does still
happens.

## The configuration of a monitor

`capio_server --print-config-json capio.yaml` prints the resolved configuration as one JSON object, by key: the
defaults, the `CAPIO_*` variables, the file and the `-o` overrides, as the server itself resolves them. capio-tools
reads it to find the socket, the address and the token, and the Headscale settings of the workflow.

The requests of the service are in the [developer guide](../developer/control_protocol.md).
