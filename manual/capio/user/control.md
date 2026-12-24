# Control service {#capio_control}

[TOC]

> [!NOTE]
> The control service is in the development version of CAPIO. CAPIO 2.0.0 does not have it.

A CAPIO server can run a control service, to which a monitor connects. The monitor sees what the server is, the other
servers that it knows, and its configuration. The keys and the tokens in the configuration are hidden.

The service is off by default. A server without it lets no monitor in and starts no thread for it.

## Turning it on

```yaml
capio:
  control:
    enabled: true
    token: "..."         # or CAPIO_CONTROL_TOKEN
    tailnet_port: 7602   # only with the 'tailnet' backend
```

A monitor connects over the backend of the servers:

| Backend                    | How a monitor connects                                                      |
|----------------------------|-----------------------------------------------------------------------------|
| `mtcl`                     | Over MTCL, to the port of the backend (`capio.backend.config.mtcl.port`)    |
| `tailnet`                  | As a node of the tailnet, to `capio.control.tailnet_port`                   |
| `none`, `mpi`, `mpisync`   | It cannot. The server warns about it when it starts                         |

A server that a monitor can reach refuses to start without a token (`capio.control.token`, or the `CAPIO_CONTROL_TOKEN`
variable). The monitor is not one of the servers: it gets no files, and nothing waits for it.

## With the tailnet

The name of the monitor in the tailnet starts with `capio-monitor-`, so that the servers do not take it for one of them. The
policy of Headscale, if there is one, must let the monitor reach `tailnet_port` of the servers.

## With MTCL

A single server that is to be monitored also uses this backend:

```sh
export CAPIO_CONTROL_TOKEN=...
capio_server -o capio.backend.selected=mtcl -o capio.control.enabled=true
```

> [!WARNING]
> MTCL does not encrypt what it sends over TCP, and the token is part of it. On a network that you do not trust, use the
> tailnet, or connect to a server on the same machine through SSH.

The requests of the service are in the [developer guide](../developer/control_protocol.md).
