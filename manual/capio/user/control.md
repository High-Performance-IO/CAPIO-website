# Control service and monitoring {#capio_control}

[TOC]

> [!NOTE]
> The control service is in the development version of CAPIO. CAPIO 2.0.0 does not have it.

A CAPIO server can run a control service, which a monitor connects to in order to watch and steer the server. The
monitor is part of [capio-tools](https://github.com/High-Performance-IO/capio-tools), a web page: see
[Monitor](https://github.com/High-Performance-IO/capio-tools/blob/master/docs/monitor.md). It
shows the topology of the workflow, the apps connected to each server, the files each server holds, the threads waiting
for something, and the latency and bandwidth between servers. It can show the contents of a file, commit it, or release
a waiting app.

The service is off by default. A server without it does not listen, starts no thread and keeps no history of its
clients.

## Turning it on

```yaml
capio:
  control:
    enabled: true
    token: "..."         # or CAPIO_CONTROL_TOKEN
    tailnet_port: 7602   # only with the 'tailnet' backend
    relay_timeout_ms: 5000
```

A monitor connects over the backend of the servers:

| Backend                    | How a monitor connects                                                      |
|----------------------------|-----------------------------------------------------------------------------|
| `mtcl`                     | Over MTCL, to the port of the backend (`capio.backend.config.mtcl.port`)    |
| `tailnet`                  | As a node of the tailnet, to `capio.control.tailnet_port`                   |
| `none`, `mpi`, `mpisync`   | It cannot. The server warns about it when it starts                         |

A server that a monitor can reach refuses to start without a token (`capio.control.token`, or the `CAPIO_CONTROL_TOKEN`
variable).

The servers of a workflow usually share one configuration file, so they all turn the service on. A request relayed to a
server that has the service off gets the answer that the service is not enabled.

## With the tailnet

The monitor joins the tailnet as a node of its own, so no server has to run on its machine. It finds the servers there, by
`capio.discovery.config.headscale.tag` if it is set, and connects to each one directly. Its name starts with
`capio-monitor-`: the servers do not take it for one of them. The monitor also shows whether each link is direct or relayed.

The policy of Headscale, if there is one, must let the monitor reach `tailnet_port` of the servers.

## With MTCL

A monitor connects to one server or more. A server relays each request meant for another server over the backend and
returns the reply, so one server is enough to see the whole workflow. The monitor is not one of the servers: it gets no
files, and nothing waits for it.

A single server that is to be monitored also uses this backend:

```sh
export CAPIO_CONTROL_TOKEN=...
capio_server -o capio.backend.selected=mtcl -o capio.control.enabled=true
```

> [!WARNING]
> MTCL does not encrypt what it sends over TCP, and the token is part of it. On a network that you do not trust, use the
> tailnet, or connect to a server on the same machine through SSH.

## Releasing a waiting app

The monitor can release an app that waits. This is a debugging tool. The server answers the app as it does when it has
nothing to wait for. An `open` of a file that nobody creates fails with `ENOENT`, a `stat` of a file nobody commits
fails with `ENOENT`, a `read` ends at the current offset (end of file), and a thread created by `clone` continues.
Waiters that answer another server, or a request with no such answer, cannot be released: a commit of their file wakes
them instead. The released waiter keeps running. When it wakes, its reply is dropped, but whatever else it does still
happens.

## The configuration of a monitor

Give capio-tools the configuration of the servers. It resolves it with the same code as they do: the defaults, the `CAPIO_*`
variables, the file and the `-o` overrides. There it finds the backend, its port and the token.
`capio_server --print-config-json capio.yaml` prints the resolved configuration as one JSON object, by key, for other
programs.

The requests of the service are in the [developer guide](../developer/control_protocol.md).
