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

Start the servers with their control service on, then the monitor, with no flags:

```sh
capio_server -o capio.control.enabled=true capio.yaml   # or set it in capio.yaml
capio-monitor
```

It finds the server that runs on this machine and connects to its control socket, wherever that is, and it follows a
server that restarts. If none runs, a window asks for the paths of `capio_server` and of the configuration of the workflow
(Tab completes them). There, `Enter` connects where the configuration says, `Ctrl-S` starts the server on this machine,
and `Esc` closes the window and waits for a server; `o` opens it again. When several run here, it lists them, and `-e`
chooses.

A server started with `Ctrl-S` runs as `capio_server -o capio.control.enabled=true capio.yaml` in the directory of the
configuration. It goes on when the monitor quits: stop it with `kill`, its pid is in the Overview. Its output goes to
`~/.local/state/capio-monitor/`. Nothing is started while another `capio_server` runs on the machine.

The monitor looks for the servers in this order:

1. `-e`: the servers given. A Unix socket (`-e /tmp/capio_control_<workflow>.sock`) or a TCP address (`-e host:7700`,
   the `capio.control.address` of a server).
2. The server that runs on this machine.
3. `-c capio.yaml`: only when none runs here, the address and the token that the configuration of the workflow tells.
   `capio_server --print-config-json` resolves the file, so it is read exactly as the servers read it. Give the path of
   `capio_server` with `--capio-server` when it is not on the `PATH`.

When the servers have a token, give it with `CAPIO_CONTROL_TOKEN` or `-t`.

### Reaching the other servers

The monitor needs to reach one server. That server answers for the others: their requests go over the CAPIO backend
(MTCL, tailnet or any other), so the monitor sees every server the first one knows. The other servers need their control
service on too (`-o capio.control.enabled=true`): one that does not shows as `control off`.

`--headscale` also lists the machines of the tailnet, and connects to their servers directly when they set
`capio.control.tailnet_port`; the monitor must then run inside the tailnet. It needs the API key of Headscale
(`CAPIO_HEADSCALE_API_KEY`), and takes the rest from the configuration of the server.

`-e` may be repeated.

## The views

(The pictures show a simulated workflow.)

![The Overview: the servers, their map and what happens](docs/overview.png)

| Key | View     | Shows                                                                                                 |
|-----|----------|-------------------------------------------------------------------------------------------------------|
| `1` | Overview | The servers, the speeds between them, the map of the network, the details of the selected server, and what happens. `g` shows its configuration, `x` moves in the speeds |
| `2` | Apps     | The apps connected to each server, how (CAPIO mem, CAPIO fs, libcapio, PyCAPIO or another), and what they do. `h` shows every app that connected |
| `3` | Files    | The files each server holds: size, state, who has them open, who waits for them. `v` shows what one holds |
| `4` | Blocked  | The apps that wait, the longest wait first, and why each one does                                      |
| `5` | Links    | The map of the network, with the round trip and the bandwidth of every link over the CAPIO backend, and both directions of the selected one. `m` measures, and tells how far it is |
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

### The network

![The Links view: every link with its round trip and bandwidth](docs/links.png)

The map is a graph of the network that forces lay out: a slow link is longer, so servers that are close in the network
are close on the map. Each link has its round trip and its bandwidth, a range when the two directions differ; the panel
on the right has each direction alone. In a tailnet, a dashed link goes through a relay.

`capio-monitor` is on the map as well, linked to the servers that it is connected to, with its entry point: their Unix
socket or their address. It reaches the other servers through those.

When the links are too many for the window, only the ones of the selected servers have their numbers.

The Overview also has every speed in a table, from the server of the row to the one of the column. After `x`, or a click
on a cell, the arrows move in it, and it scrolls when the servers are too many; the map lights the same link. `Esc`
gives the arrows back.

### Blocked apps

![The Blocked view, with a deadlock explained](docs/blocked.png)

The details tell why an app waits: which server holds the file, which app writes it, and, when that app waits too, what
for. Two apps that wait for each other are reported as a deadlock.

- `r` releases the app: the server answers it now, as if there were nothing to wait for (an `open` or a `stat` fails with
  `ENOENT`, a `read` ends as at the end of the file).
- `c` commits the file it waits for, on the server that holds it, so that every app waiting for its commit goes on.
- `Space` marks rows: `r` and `c` then act on all of them.

Both ask first: `y` or `Enter` confirms. They work from the details of a row too.

### The content of a file

![The content of a file, as bytes and as text](docs/content.png)

`v` in Files, or in Blocked for the file an app waits for, shows what the file holds: its bytes in hexadecimal, and beside
them the text they make, as UTF-8. The arrows, `PgUp`, `PgDn`, `Home` and `End` move over it, and `R` reads it again.

The monitor reads only the 4 KiB blocks that show, from the home of the file, which has all of it. The server returns the
bytes it holds and waits for nothing, so looking at a file never blocks an app. Bytes that it does not hold show as `--`:
an app that is writing keeps the last ones to itself until there are enough of them, or until it closes the file.

This needs a server with the `READ` request. An older one is reported as such, and the rest works.

### The console

```
node1 PING node2 10        latency from node1 to node2, 10 round trips
node1 PROBE node2 8388608  bandwidth from node1 to node2, with 8 MiB
node2 FILES /data          the files of node2 under /data
node2 CONFIG               the configuration of node2, secrets hidden
```

## Without the interface

```sh
capio-monitor status            # one line per server, and its apps
capio-monitor status --json     # everything the interface shows, as JSON
capio-monitor request node1 WAITERS
capio-monitor request node1 RELEASE 12
capio-monitor links --rounds 10 # latency and bandwidth of every link, as JSON
capio-monitor config            # the configuration a server runs with, secrets hidden
```

## Options

| Option                  | Default          | Meaning                                                        |
|-------------------------|------------------|----------------------------------------------------------------|
| `-c, --config FILE`     |                  | The `capio.yaml` of the workflow, when no server runs here     |
| `--capio-server PATH`   | `capio_server`   | The server that resolves `--config`                            |
| `-o, --set KEY=VALUE`   |                  | Override a setting of `--config`, as `capio_server -o`         |
| `-e, --endpoint WHERE`  | the server here  | A server to connect to: Unix socket path or `host:port`        |
| `-t, --token TOKEN`     | from `--config`  | The control token; also `CAPIO_CONTROL_TOKEN`                  |
| `--headscale`           | off              | Also find the servers in Headscale                             |
| `--headscale-api-key KEY` | from `--config` | Its API key; also `CAPIO_HEADSCALE_API_KEY`                   |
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
| `discover.rs`  | The servers that run on this machine, and their sockets                  |
| `locate.rs`    | The window that asks where CAPIO is, and the completion of paths          |
| `launch.rs`    | The server started from that window                                       |
| `content.rs`   | The window with the content of a file                                    |
| `config.rs`    | The settings of a server, or of `capio.yaml` when none runs here          |
| `headscale.rs` | The node list of Headscale                                                |
| `monitor.rs`   | The connections, the routes to every server, the snapshots, the links     |
| `poller.rs`    | The threads that refresh, run the requests and measure the links          |
| `layout.rs`    | Where the servers go on the map: the graph and its forces, with `fdg-sim`  |
| `map.rs`       | The drawing of the map, with the numbers of each link                     |
| `matrix.rs`    | The table of the speeds between the servers                               |
| `app.rs`       | The state of the interface, its keys and the mouse                        |
| `views.rs`     | What each view says: its rows, and the details of the selected one        |
| `table.rs`     | The lists: selection, marks, order, scroll, and columns that fit          |
| `console.rs`   | The line editor, and the history and completion of the console            |
| `ui.rs`        | The drawing                                                               |
| `theme.rs`, `format.rs` | The colours, and how values read                                 |

## License

MIT, as CAPIO.
