# Installation and execution {#tools_running}

## Installation

Download the static binary for Linux (x86_64 or aarch64) from the
[releases](https://github.com/High-Performance-IO/capio-tools/releases), or build it with Rust 1.88 or later, CMake 3.18
or later, a C++17 compiler, git and bash:

```sh
cargo build --release   # target/release/capio-tools
```

## Execution

```sh
capio-tools
```

Open the printed link and select a tool from the **Tools** menu. Only the monitor requires a CAPIO server.
`capio-tools --help` lists the options.

By default the page is served on the local machine only. For remote access, use `ssh -L 7780:127.0.0.1:7780 <host>` and the same link. With
`-l 0.0.0.0:7780` it listens on the network without encryption: anyone with the link can release applications and read files.
