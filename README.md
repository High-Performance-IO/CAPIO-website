# capio-monitor

A terminal interface to watch and steer the [CAPIO](https://github.com/High-Performance-IO/capio) servers of a
workflow: the servers and how they reach each other, the apps connected to each one, the files each one holds, the
apps that wait, and the latency and bandwidth between servers. It can release a waiting app or commit a file, for
debugging, and send any control request to any server.

It talks to the control service of `capio_server`, which is off unless `capio.control.enabled` is true. See
[docs/control.md](https://github.com/High-Performance-IO/capio/blob/master/docs/control.md) in CAPIO for the service
and its protocol.

## Build

```sh
cargo build --release
./target/release/capio-monitor --help
```

Rust 1.88 or later. The binary has no runtime dependency.

## Run

Start the servers with the control service on, then point the monitor at the workflow's `capio.yaml`:

```yaml
capio:
  control:
    enabled: true
    address: 0.0.0.0:7700      # optional: TCP, needs a token
    tailnet_port: 7700         # optional: inside the tailnet, needs a token
```

```sh
export CAPIO_CONTROL_TOKEN=...   # the same token as the servers, when there is one
capio-monitor -c capio.yaml
```

The monitor resolves `capio.yaml` with `capio_server --print-config-json`, so it reads the settings exactly as the
servers do, overrides (`-o key=value`) and environment variables included. Use `--capio-server` when `capio_server` is
not on the `PATH`. With no `-c`, it connects to the Unix socket of the default workflow,
`/tmp/capio_control_CAPIO.sock`.

### Reaching the servers

The monitor needs to reach one server. That server answers for the others: their requests go over the CAPIO backend
(MTCL, tailnet or any other), so the monitor sees every server the first one knows. Every direct connection adds the
servers it knows, and the Topology view tells which servers are direct and which are relayed.

- `-e /tmp/capio_control_<workflow>.sock` or `-e unix:/path`: a server on this machine.
- `-e host:7700`: a server's TCP listener (`capio.control.address`).
- `--headscale`: every online server of the tailnet, from the node list of Headscale (needs the API key and the tag
  of the configuration, and `capio.control.tailnet_port`). The monitor must run inside the tailnet.

`-e` may be repeated.

## The views

| Key | View     | Shows                                                                                                  |
|-----|----------|--------------------------------------------------------------------------------------------------------|
| 1   | Topology | Each server: state, backend, apps, files, blocked apps, uptime; the measured links, the tailnet paths (direct or DERP relay), the Headscale nodes |
| 2   | Servers  | One server in detail: version, workflow, backend, discovery, its peers; `g` shows its configuration     |
| 3   | Apps     | The apps connected to each server and how: CAPIO mem, CAPIO fs, libcapio, PyCAPIO (or another kind); `h` shows the history of the apps that connected |
| 4   | Files    | The files each server holds, their size, whether they are committed, their home, the open descriptors   |
| 5   | Blocked  | The apps that wait, what for and since when                                                             |
| 6   | Links    | The latency (median round trip) and the bandwidth between each pair of servers, over the CAPIO backend; `m` measures |
| 7   | Events   | What changed between two refreshes: apps that connect and leave, waits that start and end, commits     |
| 8   | Console  | The replies to the requests sent with `:`                                                               |

Other keys: `Tab` and the arrows move between views, `↑↓` or `j k` select, `/` filters every list, `Esc` clears the
filter, `R` refreshes now, `q` quits.

### Releasing an app

In Blocked, `r` releases the selected app: the server answers it now, as if there were nothing to wait for (an `open`
fails with `ENOENT`, a `read` ends at the end of the file). `c` commits the file the app waits for, so every app
waiting for it goes on with what it holds. Both ask first. A waiter that cannot be released says so, and `c` is the way
to wake it.

### The console

`:` opens a prompt for `<server> <request> [arguments]`, for example:

```
node1 PING node2 10        latency from node1 to node2, 10 round trips
node1 PROBE node2 8388608  bandwidth from node1 to node2, with 8 MiB
node2 FILES /data          the files of node2 under /data
node2 CONFIG               the configuration of node2, secrets hidden
```

`help` lists the requests and the servers. Requests that change a server (`COMMIT`, `RELEASE`) ask first.

## Without the interface

```sh
capio-monitor -c capio.yaml status            # one line per server, and its apps
capio-monitor -c capio.yaml status --json     # everything the interface shows, as JSON
capio-monitor -c capio.yaml request node1 WAITERS
capio-monitor -c capio.yaml request node1 RELEASE 12
capio-monitor -c capio.yaml links --rounds 10 # latency and bandwidth of every link, as JSON
capio-monitor -c capio.yaml config            # where the monitor connects
```

## Options

| Option                  | Default          | Meaning                                                        |
|-------------------------|------------------|----------------------------------------------------------------|
| `-c, --config FILE`     |                  | The `capio.yaml` of the workflow                               |
| `--capio-server PATH`   | `capio_server`   | The server that resolves `--config`                            |
| `-o, --set KEY=VALUE`   |                  | Override a setting of `--config`, as `capio_server -o`         |
| `-e, --endpoint WHERE`  | from `--config`  | A server to connect to: Unix socket path or `host:port`        |
| `-t, --token TOKEN`     | from `--config`  | The control token; also `CAPIO_CONTROL_TOKEN`                  |
| `--headscale`           | off              | Find the servers in Headscale                                  |
| `-i, --interval SECS`   | 2                | Seconds between refreshes                                      |
| `--timeout SECS`        | 10               | Seconds a request waits                                        |
| `--probe-bytes BYTES`   | 4194304          | Bytes of a bandwidth probe; 0 measures the latency only        |

## Development

```sh
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
```

The tests run against a fake control service on a Unix socket, so they need no CAPIO server.

| Module         | Does                                                                      |
|----------------|---------------------------------------------------------------------------|
| `protocol.rs`  | The frames, the requests and the replies of the control service            |
| `model.rs`     | What the replies hold                                                     |
| `config.rs`    | The settings of `capio.yaml`, from `capio_server --print-config-json`     |
| `headscale.rs` | The node list of Headscale                                                |
| `monitor.rs`   | The connections, the routes to every server, the snapshots, the links     |
| `poller.rs`    | The thread that refreshes and runs the commands of the interface          |
| `app.rs`       | The state of the interface and its keys                                   |
| `ui.rs`        | The drawing of each view                                                  |

## License

MIT, as CAPIO.
