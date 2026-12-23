# capio-monitor

A web dashboard to watch and steer the [CAPIO](https://github.com/High-Performance-IO/capio) servers of a running
workflow: servers, apps, files, blocked apps, and the speed of the links between servers.

![The Overview](docs/overview.png)

## Install

Download the static binary for Linux (x86_64 or aarch64) from the
[releases](https://github.com/High-Performance-IO/capio-monitor/releases), or build it with Rust 1.88 or later:

```sh
cargo build --release   # target/release/capio-monitor
```

## Run

Turn on the control service in every server, then start the monitor on a machine that runs one of them:

```sh
capio_server -o capio.control.enabled=true capio.yaml
capio-monitor
```

Open the link that it prints. The monitor reaches the other servers through the one it connects to. If no server runs on
the machine, the page asks for `capio_server` and its configuration, and can start one.

| To                                           | Use                                                            |
|----------------------------------------------|----------------------------------------------------------------|
| connect to a given server                    | `-e /path/to.sock` or `-e host:7700`                           |
| connect as a configuration says              | `-c capio.yaml`                                                |
| give the control token of the servers        | `CAPIO_CONTROL_TOKEN`                                          |
| see the dashboard from another machine       | `ssh -L 7780:127.0.0.1:7780 the-machine`, then the same link   |
| list the machines of Headscale               | `--headscale`, with the API key in `CAPIO_HEADSCALE_API_KEY`   |
| also change them, their routes and join keys | `--headscale-manage`                                           |

`capio-monitor --help` lists every option.

The dashboard listens on this machine only. With `-l 0.0.0.0:7780` it listens on the network, without encryption: anyone
who has the link can release apps and read files.

## Views

| Key | View     | Shows                                                                                |
|-----|----------|--------------------------------------------------------------------------------------|
| `1` | Overview | What is wrong, the servers, the longest waits, the topology and the traffic          |
| `2` | Apps     | The apps of each server, how they connect, and those that connected before           |
| `3` | Files    | The files of each server: state, size, readers and content. Also by directory        |
| `4` | Blocked  | The apps that wait, why, and any deadlock                                            |
| `5` | Network  | The topology, the latency and speed of each link, and the traffic                    |
| `6` | Events   | What changed since the monitor started                                               |
| `7` | Console  | Any control request, to any server                                                   |
| `8` | Tailnet  | The machines, routes and join keys of Headscale, with `--headscale`                  |

Click anything for its details. `/` filters, `m` measures the links, `p` pauses the page, and `?` lists the keys.

- **Dot at the top right:** green when the data is live, yellow when it is late, red when the monitor does not reply.
- **Links:** purple goes through a relay of the tailnet, and red is broken.
- **Traffic:** all that a server sends and receives in the tailnet, not only the files of CAPIO.

## Blocked apps

![The Blocked view](docs/blocked.png)

Two actions let a blocked app go on. They are for debugging, as they can make its results wrong:

- **Release** answers the app now: an `open` or a `stat` fails with `ENOENT`, and a `read` ends as at the end of the file.
- **Commit file** marks the file as complete, for every app that waits for it.

## Without the page

```sh
capio-monitor status                     # the servers and their apps (--json for everything)
capio-monitor links                      # latency and bandwidth of every link, as JSON
capio-monitor config                     # the configuration of a server, secrets hidden
capio-monitor request node1 WAITERS      # any control request
```

The requests are described in
[docs/control.md](https://github.com/High-Performance-IO/capio/blob/master/docs/control.md) of CAPIO.

## Development

```sh
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
```

The tests need no CAPIO server. The page is plain HTML, CSS and JavaScript in `src/page`, compiled into the program. A tag
`vX.Y.Z` that matches `Cargo.toml` makes a release.

## License

MIT. The licenses of the bundled libraries are in `src/page/vendor/licenses.txt`.
