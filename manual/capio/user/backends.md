# Multiple nodes {#capio_backends}

One server runs on each node. A backend carries the data between the servers, and a discovery service lets them find each
other.

## Backends

- `none`: Default. No communication between servers.
- `mtcl`: Communication through MTCL.
- `mpi`: Communication through MPI (only if built with MPI).
- `mpisync`: Like `mpi`, but with blocking receives (only if built with MPI).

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
