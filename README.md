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
servers it knows, and the Overview tells which servers are direct and which are relayed.

- `-e /tmp/capio_control_<workflow>.sock` or `-e unix:/path`: a server on this machine.
- `-e host:7700`: a server's TCP listener (`capio.control.address`).
- `--headscale`: every online server of the tailnet, from the node list of Headscale (needs the API key and the tag
  of the configuration, and `capio.control.tailnet_port`). The monitor must run inside the tailnet.

`-e` may be repeated.

## The views

(The pictures show a simulated workflow.)

![The Overview: the servers, their map and what happens](docs/overview.png)

| Key | View     | Shows                                                                                                 |
|-----|----------|-------------------------------------------------------------------------------------------------------|
| `1` | Overview | The servers, the map of their links (direct or relayed, with the latency), the details of the selected one, and what happens. `g` shows its configuration |
| `2` | Apps     | The apps connected to each server, how (CAPIO mem, CAPIO fs, libcapio, PyCAPIO or another), and what they do. `h` shows every app that connected |
| `3` | Files    | The files each server holds: size, state, who has them open, who waits for them                        |
| `4` | Blocked  | The apps that wait, the longest wait first, and why each one does                                      |
| `5` | Links    | The round trip and the bandwidth between each pair of servers, over the CAPIO backend. `m` measures    |
| `6` | Events   | What changed: apps that connect and leave, waits that start and end, commits, servers that go away     |
| `7` | Console  | Any request to any server, with completion (Tab) and history                                           |

`?` lists every key. The ones that matter everywhere:

| Key                | Does                                                                              |
|--------------------|-----------------------------------------------------------------------------------|
| `Tab`, `1`-`7`     | Go to a view                                                                      |
| arrows, `j` `k`    | Select. The selection stays on the same app or file when a refresh moves the rows |
| `Enter`            | Everything about the selected row                                                 |
| `/`                | Keep the rows with these words                                                    |
| `s` `S`            | Sort by the next column, turn the order around                                    |
| `f`                | Show only the server of the selected row                                          |
| `Esc`              | Undo the marks, then the filter, then the server                                  |
| `p`                | Pause: what is on the screen stays still                                          |
| `m`                | Measure every link                                                                |
| `q`                | Quit                                                                              |

The mouse works too: click a view, a row, a link, or the title of a column to sort by it. Hold Shift to select text, as
without the monitor.

### Blocked apps

![The Blocked view, with a deadlock explained](docs/blocked.png)

The details tell why an app waits: which server holds the file, which app writes it, and, when that app waits too, what
for. Two apps that wait for each other are reported as a deadlock.

- `r` releases the app: the server answers it now, as if there were nothing to wait for (an `open` or a `stat` fails with
  `ENOENT`, a `read` ends as at the end of the file).
- `c` commits the file it waits for, on the server that holds it, so that every app waiting for its commit goes on.
- `Space` marks rows: `r` and `c` then act on all of them.

Both ask first, and only `y` confirms.

### The console

```
node1 PING node2 10        latency from node1 to node2, 10 round trips
node1 PROBE node2 8388608  bandwidth from node1 to node2, with 8 MiB
node2 FILES /data          the files of node2 under /data
node2 CONFIG               the configuration of node2, secrets hidden
```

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
| `poller.rs`    | The threads that refresh, run the requests and measure the links          |
| `app.rs`       | The state of the interface, its keys and the mouse                        |
| `views.rs`     | What each view says: its rows, and the details of the selected one        |
| `table.rs`     | The lists: selection, marks, order, scroll, and columns that fit          |
| `console.rs`   | The line editor, and the history and completion of the console            |
| `ui.rs`        | The drawing                                                               |
| `theme.rs`, `format.rs` | The colours, and how values read                                 |

## License

MIT, as CAPIO.
