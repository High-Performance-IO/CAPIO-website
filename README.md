<img src="src/page/icons/capio-tools.svg" alt="CAPIO tools" width="420">

# capio-tools

Tools for [CAPIO](https://github.com/High-Performance-IO/capio), in one program with a web page:

- **Monitor:** shows and controls the servers of a running workflow ([guide](manual/tools/user/monitor.md)).
- **CAPIO-CL:** creates and edits the [CAPIO-CL](https://github.com/High-Performance-IO/CAPIO-CL)
  file of a workflow. Files of older versions are upgraded when opened.
- **CAPIO configuration:** creates and edits the configuration file of `capio_server`, `capio.yaml`.

- **Manual:** the documentation of CAPIO, CAPIO-CL, PyCAPIO, CALF and capio-tools, for the latest releases and for the
  development versions. Its pages are in [`manual/`](manual/index.md).

The source of the [CAPIO website](https://capio.hpc4ai.it) is in [`website/`](website/README.md).

![The CAPIO-CL tool](manual/tools/media/workflow.png)

## Install

Download the static binary for Linux (x86_64 or aarch64) from the
[releases](https://github.com/High-Performance-IO/capio-tools/releases), or build it with Rust 1.88 or later, CMake 3.18
or later, a C++17 compiler, git, bash and Python 3.11 or later:

```sh
cargo build --release   # target/release/capio-tools
```

## Run

```sh
capio-tools
```

Open the printed link and select a tool. Only the monitor requires a CAPIO server.
`capio-tools --help` lists the options.

By default the page is served on the local machine only. For remote access, use `ssh -L 7780:127.0.0.1:7780 <host>` and the same link. With
`-l 0.0.0.0:7780` it listens on the network without encryption: anyone with the link can release applications and read files.

## Development

See the [developer guide](manual/tools/developer/index.md).

## License

MIT. The licenses of the bundled libraries are in `src/page/vendor/licenses.txt` and `native/licenses.txt`.
