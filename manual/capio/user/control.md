# Control service {#capio_control}

[TOC]

> [!NOTE]
> The control service is in the development version of CAPIO. CAPIO 2.0.0 does not have it.

A CAPIO server can run a control service, to which a monitor connects. The monitor sees:

- what the server is, and its configuration, with the keys and the tokens hidden;
- the other servers that it knows, and how fast the links to them are;
- the applications that are connected, and the ones that left (the last 4096);
- the files, which part of each one is on the server, and their content;
- the applications that wait, and for what.

The monitor can also help a workflow that is stuck:

- **Commit a file** that its producer does not commit. Its readers then take it as complete, with the data that it has.
- **Release an application** that waits. It gets the answer that it would get if there were nothing to wait for: a file that
  does not exist for an `open` or a `stat`, the end of the file for a `read`. Some waits cannot be released, such as the ones
  for data of another server: commit their file instead.

The service is off by default. A server without it lets no monitor in and starts no thread for it.

## Turning it on

```yaml
capio:
  control:
    enabled: true
    token: "..."         # or CAPIO_CONTROL_TOKEN
```

Nothing else is needed: a monitor connects over the backend that the servers use.

| Backend                    | How a monitor connects                                                      |
|----------------------------|-----------------------------------------------------------------------------|
| `mtcl`                     | Over MTCL, to the port of the backend (`capio.backend.config.mtcl.port`)    |
| `tailnet`                  | As a node of the tailnet, to `capio.control.tailnet_port` (7602)            |
| `none`, `mpi`, `mpisync`   | It cannot. The server warns about it when it starts                         |

A server that a monitor can reach refuses to start without a token (`capio.control.token`, or the `CAPIO_CONTROL_TOKEN`
variable). The monitor is not one of the servers: it gets no files, and nothing waits for it.

One server is enough to reach the others: it relays the requests of the monitor to them over the backend. A server waits
`capio.control.relay_timeout_ms` (5000) for the reply of another one. Turn the service on in every server that is to be
monitored: one with the service off only answers that it is off.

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
