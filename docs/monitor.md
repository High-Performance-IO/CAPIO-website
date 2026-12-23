# Monitor

It watches and steers the CAPIO servers of a running workflow: servers, apps, files, blocked apps, and the speed of the
links between servers.

![The Overview](media/overview.png)

## Start

No CAPIO server is needed on the machine of the monitor. Give it the configuration that the servers run with:

```sh
capio-tools -c capio.yaml
```

Without `-c`, the page asks for the configuration.

### Servers in a tailnet

The monitor joins the tailnet as a node of its own, with the code of CAPIO: it needs neither Tailscale nor root. Then it
connects to every server directly. The configuration of the servers must have:

```yaml
capio:
  backend:
    selected: tailnet       # with its control_url
  control:
    enabled: true
    tailnet_port: 7602
    token: "..."            # or CAPIO_CONTROL_TOKEN, for the servers and for the monitor
```

- **With a key** (`auth_key`, or `CAPIO_TAILNET_AUTHKEY`), the node joins at once and is temporary. The key must be reusable,
  as the servers join with it too.
- **Without a key**, the page shows an address where you log in to add the node. This is asked once: the node keeps its
  identity in `~/.local/state/capio-tools/tailnet`.

The name of the node is `capio-monitor-` and the name of the machine. The first contact with the servers can take some
seconds.

### Servers with MTCL

The monitor connects with MTCL to the port of the backend. The configuration of the servers must have:

```yaml
capio:
  backend:
    selected: mtcl          # also for a single server
  control:
    enabled: true
    token: "..."            # or CAPIO_CONTROL_TOKEN, for the servers and for the monitor
```

With `-c capio.yaml` alone, the monitor connects to the server on its own machine. For a server on another machine, give its
address: `-e host:7600`. One server is enough: it relays the requests to the others. MTCL encrypts nothing, not even the
token.

The servers with the backends `none` and `mpi` cannot be watched.

| To                                           | Use                                                               |
|----------------------------------------------|-------------------------------------------------------------------|
| connect as a configuration says              | `-c capio.yaml`                                                   |
| change a setting of it                       | `-o capio.control.tailnet_port=7602`                              |
| connect to a given MTCL server               | `-e host:7600`                                                    |
| give the control token of the servers        | `CAPIO_CONTROL_TOKEN`                                             |
| see the dashboard from another machine       | `ssh -L 7780:127.0.0.1:7780 the-machine`, then the same link      |
| list the machines of Headscale               | `--headscale`, with the API key in `CAPIO_HEADSCALE_API_KEY`      |
| also change them, their routes and join keys | `--headscale-manage`                                              |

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

![The Network view](media/network.png)

## Blocked apps

![The Blocked view](media/blocked.png)

Two actions let a blocked app go on. They are for debugging, as they can make its results wrong:

- **Release** answers the app now: an `open` or a `stat` fails with `ENOENT`, and a `read` ends as at the end of the file.
- **Commit file** marks the file as complete, for every app that waits for it.

## Without the page

```sh
capio-tools -c capio.yaml status                  # the servers and their apps (--json for everything)
capio-tools -c capio.yaml links                   # latency and bandwidth of every link, as JSON
capio-tools -c capio.yaml config                  # the configuration of a server, secrets hidden
capio-tools -c capio.yaml request node1 WAITERS   # any control request
```

The requests are described in
[pull request 424](https://github.com/High-Performance-IO/capio/pull/424) of CAPIO.
