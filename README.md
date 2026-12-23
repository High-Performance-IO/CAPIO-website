# capio-monitor

A web dashboard to watch and steer the [CAPIO](https://github.com/High-Performance-IO/capio) servers of a workflow: the
servers and how they reach each other, the apps connected to each one, the files each one holds, the apps that wait and
why, and the latency and bandwidth between servers. It can release a waiting app or commit a file, for debugging, and
send any control request to any server.

It is one program, written in Rust, with the page inside. It talks to the control service of `capio_server`, which is
off unless `capio.control.enabled` is true. See
[docs/control.md](https://github.com/High-Performance-IO/capio/blob/master/docs/control.md) in CAPIO for the service and
its protocol.

![The Overview: health, servers, blocked apps, topology and traffic](docs/overview.png)

(The pictures show a simulated workflow.)

## Install

Every [release](https://github.com/High-Performance-IO/capio-monitor/releases) has the program for Linux on x86_64 and
aarch64. It is one static binary, which runs on any distribution:

```sh
curl -LO https://github.com/High-Performance-IO/capio-monitor/releases/download/v0.1.0/capio-monitor-v0.1.0-linux-x86_64.tar.gz
tar xzf capio-monitor-v0.1.0-linux-x86_64.tar.gz
./capio-monitor-v0.1.0-linux-x86_64/capio-monitor --help
```

## Build

```sh
cargo build --release
./target/release/capio-monitor --help
```

Rust 1.88 or later. The program needs nothing else to run, and the page loads nothing from the Internet.

## Run

Start the servers with their control service on, then the monitor, with no flags:

```sh
capio_server -o capio.control.enabled=true capio.yaml   # or set it in capio.yaml
capio-monitor
```

It prints a link, `http://127.0.0.1:7780/#token=...`: open it in a browser. Ctrl-C ends the monitor, and the servers go
on. When port 7780 is taken it uses the next free one.

The monitor finds the server that runs on this machine and connects to its control socket, wherever that is, and it
follows a server that restarts. If none runs, the page asks for the paths of `capio_server` and of the configuration of
the workflow. It then connects where the configuration says, or starts the server on this machine. When several servers
run here, the page lists them to choose from. `Connect` at the top opens the same form again.

A server started from the page runs as `capio_server -o capio.control.enabled=true capio.yaml` in the directory of the
configuration. It goes on when the monitor ends. Its output goes to `~/.local/state/capio-monitor/`. Nothing is started
while another `capio_server` runs on the machine. A server of this machine can be stopped from its details.

The monitor looks for the servers in this order:

1. `-e`: the servers given. A Unix socket (`-e /tmp/capio_control_<workflow>.sock`) or a TCP address (`-e host:7700`,
   the `capio.control.address` of a server). `-e` may be repeated.
2. The server that runs on this machine.
3. `-c capio.yaml`: only when none runs here, the address and the token that the configuration of the workflow tells.
   `capio_server --print-config-json` resolves the file, so it is read exactly as the servers read it. Give the path of
   `capio_server` with `--capio-server` when it is not on the `PATH`.

When the servers have a token, give it with `CAPIO_CONTROL_TOKEN` or `-t`.

### From another machine

The dashboard listens on this machine only. To see it from another one, use an SSH tunnel, and open the link that the
monitor printed there:

```sh
ssh -L 7780:127.0.0.1:7780 the-machine
```

`-l 0.0.0.0:7780` makes it listen on the network instead. What it sends is then not encrypted, and anyone who has the
link can use it. On the network, the page does not choose, start or stop the servers of its machine, and does not change
the tailnet.

### Who can use it

The page can release apps, stop servers and read files, so:

- every request needs the access token, which is a new one each time the monitor starts. It keeps out the other users
  of the machine, who can reach the port too. `CAPIO_MONITOR_ACCESS_TOKEN` sets one that stays the same;
- a request made by another web page is refused, and so is one for a host name that is not a numeric address or
  `localhost`. `--allow-host NAME` adds a name;
- the page never gets the control token of the servers or the key of Headscale, and secrets in a configuration are
  hidden;
- what changes a server asks for confirmation first.

### Reaching the other servers

The monitor needs to reach one server. That server answers for the others: their requests go over the CAPIO backend
(MTCL, tailnet or any other), so the monitor sees every server the first one knows. The other servers need their control
service on too (`-o capio.control.enabled=true`): one that does not shows as `control service off`.

With the tailnet backend, the machines of the tailnet where no server answers are listed too, in grey.

`--headscale` reads the list of machines from Headscale, and connects to their servers directly when they set
`capio.control.tailnet_port`; the monitor must then run inside the tailnet. Give the API key with
`CAPIO_HEADSCALE_API_KEY`. The address of Headscale is the `capio.backend.config.tailnet.control_url` of the servers.
Every machine is listed, unless `capio.discovery.config.headscale.tag` is set: then only those with that tag.

## The views

| Key | View     | Shows |
|-----|----------|-------|
| `1` | Overview | What is wrong, if anything. The servers, the longest waits and their cause, the network topology, the server traffic, the app activity and the recent events |
| `2` | Apps     | The apps connected to each server, how (CAPIO mem, CAPIO fs, libcapio, PyCAPIO or another), what they do and write. `History` lists the apps that connected before |
| `3` | Files    | The files each server holds: state, size, how fast they grow, who has them open, who waits for them, and what they hold. `Directories` has one row for each directory |
| `4` | Blocked  | The apps that wait, the longest wait first, and why each one does |
| `5` | Network  | The network topology, the latency and speed of each link, and the server traffic |
| `6` | Events   | What changed since the monitor started: apps, waits, commits, servers, and what you did |
| `7` | Console  | Any request to any server. The reply shows as tables, with readable sizes and times; `Raw JSON` shows it as it came |
| `8` | Tailnet  | With `--headscale`: the machines, their routes and the join keys of Headscale |

Click a server, an app, a file, a wait or a link for everything about it. Click the title of a column to sort by it.
`/` goes to the filter, `m` measures the links, `p` pauses the page, `o` opens the choice of the server, `Esc` closes
the details, and `?` lists the keys.

The page refreshes by itself, and shows what each server answers as soon as it arrives. The dot at the top right is green
while the data is live, yellow when it is late, and red when the monitor itself does not reply. Its tooltip tells the age
of the data. A single server that is late has a yellow dot beside its state. It counts as down after 30 seconds without a
reply.

A server is read again after `--interval`, or later when it replies slowly: after 30 times as long as its reply took, up
to 8 seconds, and up to 30 seconds for its list of files. The details of a server tell when its files were last read.

### Server traffic

![The traffic of a server, by connection](docs/traffic.png)

In a tailnet, a chart shows how fast each server receives and sends, with one line for each server. The line is the sum of
both, and the tooltip tells the two parts. Choose a server in the list, or click its name, to see what it receives (RX)
and sends (TX), and each of its connections as a line. The chart comes from the byte counters that the servers report, so
it costs no more requests. It counts all the traffic of the tailnet, not only the files of CAPIO.

### Files

A run can hold tens of thousands of files, so they show a page at a time. The filter, the order and the server apply to
all of them, not only to the page. Under `Directories`, a click on a directory shows its files. A file that several
servers hold is listed once for each. A CAPIO server lists 10,000 files at most: the page tells which ones have more.

### Network topology

![The network topology](docs/network.png)

The topology shows the servers that are up, and the links between those that know each other, with their latency and
bandwidth. A slow link is longer. A dashed purple link goes through a relay of the tailnet, and a red one is broken:
the two servers do not list each other. A server has a double purple border when most of its links are relayed, and its
tooltip tells how many. The same links are purple in the table of the link speeds. Machines without a server that answers are dashed boxes below, with no links. The monitor
is on the map as well, with its entry point. When there are many servers, point at one, and the others show the latency
and the bandwidth of their link to it. Drag a server to move it, or the background to move the map, and zoom with the
buttons or with Ctrl and the wheel. A click on a server or a link opens its details.

`Measure links` measures the latency and the bandwidth of every link in both directions, and tells how far it
is. While a page is open, the latency alone is also measured every 30 seconds, with 3 small messages for each link,
so that the details of a link show how it changes. `--ping-interval 0` turns this off.

### Tailnet

![The Tailnet view](docs/tailnet.png)

With `--headscale`, this view lists every machine of Headscale: whether it is online and runs a CAPIO server, its user or
tags, addresses, routes and login expiry. It also lists the join keys, without the part that makes them work.

It is read-only, unless the monitor starts with `--headscale-manage`. The page can then:

- rename, tag, expire and delete a machine, and disable its login expiry;
- approve and withdraw the routes that a machine offers;
- create, expire and delete join keys. A new key shows once, and the monitor does not keep it.

Each change asks for confirmation, and lists the CAPIO server and the apps that lose the network with it. Headscale
accepts only the tags that its access policy defines. A machine that gets a tag no longer belongs to its user, and this
cannot be undone. Users, API keys and the access policy are left to the `headscale` command.

The page cannot change the tailnet when it listens on the network (`-l`), even with `--headscale-manage`.

This uses the `/api/v1` of Headscale, and was tested with version 0.29.8. Headscale announces that version 0.33 removes
that API. The machines that wait to join are not shown.

### Blocked apps

![The Blocked view, with a deadlock explained](docs/blocked.png)

The details tell why an app waits: which server holds the file, which app writes it, and, when that app waits too, what
for. Apps that wait for each other are reported as a deadlock.

- **Release**: the server answers the app now, as if there were nothing to wait for. An `open` or a `stat` fails with
  `ENOENT`, and a `read` ends as at the end of the file.
- **Commit file**: the file the app waits for counts as complete, on the server that holds it, so that every app waiting
  for its commit goes on.

Select several rows to release or commit them together.

### The content of a file

![The content of a file, as bytes and as text](docs/content.png)

`View` shows what a file holds, a block of 4 KiB at a time: its bytes in hexadecimal, and beside them the text they
make, as UTF-8.

The block is read from the home of the file, which has all of it. The server returns the bytes it holds and waits for
nothing, so looking at a file never blocks an app. Bytes that it does not hold show as `--`: an app that is writing keeps
the last ones to itself until there are enough of them, or until it closes the file.

This needs a server with the `READ` request. An older one is reported as such, and the rest works.

## Without the page

```sh
capio-monitor status            # one line per server, and its apps
capio-monitor status --json     # everything the servers answer, as JSON
capio-monitor request node1 WAITERS
capio-monitor request node1 RELEASE 12
capio-monitor links --rounds 10 # latency and bandwidth of every link, as JSON
capio-monitor config            # the configuration a server runs with, secrets hidden
```

## Options

| Option                      | Default          | Meaning                                                       |
|-----------------------------|------------------|---------------------------------------------------------------|
| `-l, --listen ADDRESS:PORT` | `127.0.0.1:7780` | Where the dashboard listens                                   |
| `--access-token TOKEN`      | a new one        | The token of the page; also `CAPIO_MONITOR_ACCESS_TOKEN`      |
| `--allow-host NAME`         |                  | Another host name that the dashboard is reached by            |
| `--ping-interval SECS`      | 30               | Seconds between automatic latency measurements; 0: off |
| `-c, --config FILE`         |                  | The `capio.yaml` of the workflow, when no server runs here    |
| `--capio-server PATH`       | `capio_server`   | The server that resolves `--config`                           |
| `-o, --set KEY=VALUE`       |                  | Override a setting of `--config`, as `capio_server -o`        |
| `-e, --endpoint WHERE`      | the server here  | A server to connect to: Unix socket path or `host:port`       |
| `-t, --token TOKEN`         | from `--config`  | The control token; also `CAPIO_CONTROL_TOKEN`                 |
| `--headscale`               | off              | Also list the machines of Headscale                           |
| `--headscale-manage`        | off              | Let the page change the tailnet                               |
| `--headscale-api-key KEY`   |                  | Its API key; also `CAPIO_HEADSCALE_API_KEY`                   |
| `-i, --interval SECS`       | 2                | Seconds between refreshes, for servers that reply fast         |
| `--timeout SECS`            | 10               | Seconds a request waits                                       |
| `--probe-bytes BYTES`       | 4194304          | Bytes of a bandwidth probe; 0 measures the latency only       |

## Development

```sh
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
```

The tests run against a fake control service on a Unix socket, so they need no CAPIO server.

| Module         | Does                                                                      |
|----------------|---------------------------------------------------------------------------|
| `protocol.rs`  | The frames, the requests and the replies of the control service           |
| `model.rs`     | What the replies hold                                                     |
| `discover.rs`  | The servers that run on this machine, and their sockets                   |
| `paths.rs`     | The paths typed in the form that looks for CAPIO                          |
| `launch.rs`    | The server started from that form                                         |
| `config.rs`    | The settings of a server, or of `capio.yaml` when none runs here          |
| `headscale.rs` | The API of Headscale: its machines, routes and join keys                  |
| `monitor.rs`   | The connections, the routes to every server, the snapshots, the links     |
| `poller.rs`    | The threads that find the servers, run the requests and measure the links |
| `refresher.rs` | Which server is read, for what, and when                                  |
| `causes.rs`    | Why an app waits                                                          |
| `state.rs`     | What the dashboard knows: the last snapshot, the events and the histories |
| `files.rs`     | The files, searched, sorted and cut into pages                            |
| `view.rs`      | That state as JSON for the page, and what is wrong                        |
| `content.rs`   | A block of a file, as bytes and text                                      |
| `guard.rs`     | The access token and the other checks on a request                        |
| `web.rs`       | The web server: the page, its stream and the actions                      |
| `page/`        | The page: `views.js` what it shows, `map.js` the map, `chart.js` the charts, `island.js` the place of a library in the page, `reply.js` the replies of the console, `tailnet.js` the Tailnet view, `traffic.js` the server traffic, `pager.js` the pages of a list, `dom.js` the elements, `app.js` the rest |

The page is plain HTML, CSS and JavaScript, compiled into the program: there is nothing else to build.
[Cytoscape.js](https://js.cytoscape.org) with its fCoSE layout draws the map, and [uPlot](https://github.com/leeoniya/uPlot)
the charts. They are in `src/page/vendor`, as published on npm, with their versions and licenses in `licenses.txt`. A page that is
open receives the changes over `/api/stream` (server-sent events). `GET /api/state`, with the header
`Authorization: Bearer <access token>`, gives a script everything the page knows but the files. `POST /api/files`
gives a page of these, for a JSON body such as `{"text": "chr1n", "sort": "size", "down": true, "page": 1, "size": 100}`.

## License

MIT, as CAPIO.
