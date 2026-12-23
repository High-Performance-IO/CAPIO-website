# Multiple nodes {#capio_backends}

One server runs on each node. A backend carries the data between the servers, and a discovery service lets them find each
other.

## Backends

- `none`: Default. No communication between servers.
- `mtcl`: Communication through MTCL.
- `mpi`: Communication through MPI (only if built with MPI).
- `mpisync`: Like `mpi`, but with blocking receives (only if built with MPI).
- `tailnet`: Communication over a private virtual network (only if built with `-DCAPIO_ENABLE_TAILNET=ON`), see
  [Tailnet](#tailnet).

Use the `capio.backend.config.mtcl.*` keys to configure the MTCL backend, for example:

```bash
capio_server -o capio.backend.selected=mtcl -o capio.backend.config.mtcl.protocol=TCP \
  -o capio.backend.config.mtcl.port=7600 -o capio.backend.config.mtcl.poll_interval_us=1000000
```

If omitted, MTCL defaults to `TCP`, port 7600 and a poll interval of 1000000 microseconds. See the
[MTCL repository](https://github.com/ParaGroup/MTCL) for supported protocols and their requirements.

If the server cannot listen on the MTCL port (for example because another process already uses it), it prints an error
and exits instead of starting.

By default, each server advertises its hostname, and the other servers connect to it through that name. On clusters
where the hostname resolves to a slow interface (e.g. a management Ethernet network), set `CAPIO_MTCL_ADVERTISE_HOST`
on each server to the address of the interface to use on that node (e.g. its InfiniBand IP):

```bash
CAPIO_MTCL_ADVERTISE_HOST=10.10.0.12 \
  capio_server -o capiocl.config_path=conf.json -o capio.backend.selected=mtcl
```

The value is specific to each node, so it has to be set separately for every server. Nodes are still identified by
their hostname. All servers must run a CAPIO version that supports this variable, because it changes the format of the
advertised token.

## Discovery

With `capio.discovery.selected=mcast`, the default, the servers find each other over UDP multicast.

With `capio.discovery.selected=fs`, the token directory must be on a file system shared by all nodes. Each server
publishes its token as `<hostname>.capio`; hidden files in the directory are tokens still being written and are
ignored.

With `capio.discovery.selected=headscale`, the servers find each other among the machines of the tailnet. It works only with
the `tailnet` backend.

## Tailnet

The `tailnet` backend runs the traffic between servers on a private virtual network that only CAPIO sees: each server
joins your [Headscale](https://github.com/juanfont/headscale) as a userspace WireGuard node (through
[libtailscale](https://github.com/tailscale/libtailscale)), with no root, no TUN device and no system-wide Tailscale.

It is **not built by default**: configure with `-DCAPIO_ENABLE_TAILNET=ON` (needs Go to build libtailscale). Without it,
the options of the backend and of the discovery are accepted and ignored, and asking for the `tailnet` backend or the
`headscale` discovery gives a warning and falls back (to `none`, and to `fs`).

- `capio.backend.config.tailnet.control_url`, `.auth_key`, `.hostname`, `.port`, `.state_dir`: URL of Headscale, the
  pre-auth key to join it, name of this server in the tailnet (default: the host name of the machine, as for the other
  backends), port on which every server listens (default 7601), and where the node keeps its state.
- `capio.discovery.config.headscale.tag`: optional. The servers of a workflow find each other without it, as they tell
  each other its name when they connect. With a tag, only the machines that have it are contacted; they get it from their
  pre-auth key, or by hand in Headscale.
- `auth_key` is optional too: without it, the server prints a URL to open to add the node. It is a secret: it can also be
  given as `CAPIO_TAILNET_AUTHKEY` (the file wins), and `--print-config` shows it.

The [Tailnet](../../tools/user/tailnet.md) page of the capio-tools guide explains how to deploy Headscale on a machine with a
public IP, with a script that does it, and how to run the servers.
