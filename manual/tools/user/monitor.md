# Monitor {#tools_monitor}

[TOC]

It watches and steers the CAPIO servers of a running workflow: servers, apps, files, blocked apps, and the speed of the
links between servers.

![The Overview](../media/overview.png)

## Start

Turn on the control service in every server, then start `capio-tools` on a machine that runs one of them:

```sh
capio_server -o capio.control.enabled=true capio.yaml
capio-tools
```

It reaches the other servers through the one it connects to. If no server runs on the machine, the page asks for
`capio_server` and its configuration, and can start one.

| To                                           | Use                                                            |
|----------------------------------------------|----------------------------------------------------------------|
| connect to a given server                    | `-e /path/to.sock` or `-e host:7700`                           |
| connect as a configuration says              | `-c capio.yaml`                                                |
| give the control token of the servers        | `CAPIO_CONTROL_TOKEN`                                          |
| see the dashboard from another machine       | `ssh -L 7780:127.0.0.1:7780 the-machine`, then the same link   |
| list the machines of Headscale               | `--headscale`, with the API key in `CAPIO_HEADSCALE_API_KEY`   |
| also change them, their routes and join keys | `--headscale-manage`                                           |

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

![The Network view](../media/network.png)

## Blocked apps

![The Blocked view](../media/blocked.png)

Two actions let a blocked app go on. They are for debugging, as they can make its results wrong:

- **Release** answers the app now: an `open` or a `stat` fails with `ENOENT`, and a `read` ends as at the end of the file.
- **Commit file** marks the file as complete, for every app that waits for it.

## Without the page

```sh
capio-tools status                     # the servers and their apps (--json for everything)
capio-tools links                      # latency and bandwidth of every link, as JSON
capio-tools config                     # the configuration of a server, secrets hidden
capio-tools request node1 WAITERS      # any control request
```

The requests are described in
[docs/control.md](https://github.com/High-Performance-IO/capio/blob/master/docs/control.md) of CAPIO.
