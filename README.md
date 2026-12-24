<img src="src/page/icons/capio-tools.svg" alt="CAPIO tools" width="420">

# capio-tools

Tools for [CAPIO](https://github.com/High-Performance-IO/capio), in one desktop application:

- **Monitor:** shows and controls the servers of a running workflow ([guide](docs/monitor.md)).
- **CAPIO-CL:** creates and edits the [CAPIO-CL](https://github.com/High-Performance-IO/CAPIO-CL)
  file of a workflow. Files of older versions are upgraded when opened.
- **CAPIO configuration:** creates and edits the configuration file of `capio_server`, `capio.yaml`.
- **Manual:** the documentation of CAPIO, CAPIO-CL, PyCAPIO and CALF, for the latest releases and for the development
  versions. Its pages are in [`manual/`](manual).

The source of the [CAPIO website](https://capio.hpc4ai.it) is in [`website/`](website/README.md).

![The CAPIO-CL tool](docs/media/workflow.png)

## Install

The [releases](https://github.com/High-Performance-IO/capio-tools/releases) have, for Linux on x86_64 and aarch64:

| File                    | For                                                                                         |
|-------------------------|---------------------------------------------------------------------------------------------|
| `capio-tools-*.deb`     | Ubuntu 24.04, Debian 13 or later: the application, with its entry in the menu               |
| `*-commands.tar.gz`     | a cluster, or a machine with no screen: one static program with the commands, but no window |

To build the application, install Rust 1.92 or later, CMake 3.18 or later, a C++17 compiler, Go 1.27.4 or later, git, bash,
Python 3.11 or later and WebKitGTK (`libwebkit2gtk-4.1-dev`):

```sh
cargo build --release                         # target/release/capio-tools
cargo build --release --no-default-features   # without the window, and without WebKitGTK
```

## Run

```sh
capio-tools
```

A window opens: select a tool. Or start capio-tools from the menu of the applications. The monitor connects to the
servers of a workflow, on other machines too. `capio-tools --help` lists the options.

The window is served inside the program, so nothing listens on the network.

## Development

See [`docs/`](docs/README.md).

## License

MIT. The licenses of the bundled libraries are in `src/page/vendor/licenses.txt` and `native/licenses.txt`.
