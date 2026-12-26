# Monitor

It watches and steers the CAPIO servers of a running workflow: servers, apps, files, blocked apps, and the speed of the
links between servers.

![The Overview](media/overview.png)

## Start

```sh
capio-tools                  # on the machine of a server: nothing else is needed
capio-tools -c capio.yaml    # on any other machine, with the configuration that the servers run with
```

In the window, *Connect* and then *Browse…* chooses the configuration too.

The monitor finds the servers by itself, over the backend that they use, and connects to each one. On the machine of a server
it takes the settings from the server that runs there, and it also connects to one that starts later. It must run as the
same user.

The servers let a monitor in only if their configuration has:

```yaml
capio:
  control:
    enabled: true
    token: "..."            # or CAPIO_CONTROL_TOKEN, for the servers and for the monitor
```

The token is a password that you choose: any long text, the same for the servers and the monitor. *CAPIO configuration*
generates one, and so does `openssl rand -hex 32`.

| Backend of the servers | How the monitor finds them                                                                                   |
|------------------------|--------------------------------------------------------------------------------------------------------------|
| `tailnet`              | It joins the tailnet as a node of its own, and takes the machines there, or those with the tag of the servers |
| `mtcl`                 | It listens to the servers as they do to each other: multicast, or the directory of `discovery.selected: fs`    |
| `none`, `mpi`          | They cannot be watched. For a single server, select `mtcl`                                                   |

### In a tailnet

The monitor needs neither Tailscale nor root.

- **With a key** (`auth_key`, or `CAPIO_TAILNET_AUTHKEY`), the node joins at once and is temporary. The key must be reusable,
  as the servers join with it too.
- **Without a key**, the window shows an address where you log in to add the node. This is asked once: the node keeps its
  identity in `~/.local/state/capio-tools/tailnet`.

The name of the node is `capio-monitor-` and the name of the machine. The first contact with the servers can take some
seconds.

### With MTCL

- With only the token, and no server on this machine, the monitor listens to the default multicast group.
- Multicast stays in the local network. From another one, give the address of each server: `-e host:7600`.
- MTCL encrypts nothing, not even the token, and the monitor sends the token to the servers that it hears: use it in a network
  that you trust.

| To                                           | Use                                                               |
|----------------------------------------------|-------------------------------------------------------------------|
| connect as a configuration says              | `-c capio.yaml`                                                   |
| change a setting of it                       | `-o capio.discovery.config.mcast.port=22335`                      |
| connect to MTCL servers that are not found   | `-e host:7600`                                                    |
| give the control token of the servers        | `CAPIO_CONTROL_TOKEN`                                             |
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

Click anything for its details. `/` filters, `m` measures the links, `p` pauses the view, and `?` lists the keys.

- **Dot at the top right:** green when the data is live, yellow when it is late, red when the monitor does not reply.
- **Links:** purple goes through a relay of the tailnet, and red is broken.
- **Traffic:** all that a server sends and receives in the tailnet, not only the files of CAPIO.

![The Network view](media/network.png)

## Blocked apps

![The Blocked view](media/blocked.png)

Two actions let a blocked app go on. They are for debugging, as they can make its results wrong:

- **Release** answers the app now: an `open` or a `stat` fails with `ENOENT`, and a `read` ends as at the end of the file.
- **Commit file** marks the file as complete, for every app that waits for it.

## Without the window

```sh
capio-tools status                  # the servers and their apps (--json for everything)
capio-tools links                   # latency and bandwidth of every link, as JSON
capio-tools config                  # the configuration of a server, secrets hidden
capio-tools request node1 WAITERS   # any control request
```

The manual describes the requests. A server answers those that its version of CAPIO has: the window tells what is missing.
