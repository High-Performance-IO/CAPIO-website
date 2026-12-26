<img src="assets/icons/capio-tools.svg" alt="CAPIO tools" width="420">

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

The [releases](https://github.com/High-Performance-IO/capio-tools/releases) have:

| File                    | For                                                                                                 |
|-------------------------|-----------------------------------------------------------------------------------------------------|
| `capio-tools-*.deb`     | Ubuntu 24.04, Debian 13 or later, on x86_64 and aarch64: the application, with its entry in the menu |
| `*-commands.tar.gz`     | a cluster, or a machine with no screen, on Linux: one static program with the commands, but no window |
| `*-macos-arm64.dmg`     | macOS 11 or later on Apple silicon: drag `capio-tools.app` to Applications                          |

The application for macOS is not notarized: the first time, open it with right click, then Open. On macOS the monitor
reaches the servers over MTCL or a tailnet, since CAPIO servers only run on Linux.

To build the application, on Linux or macOS, install Rust 1.95 or later, CMake 3.18 or later, a C++17 compiler, Go 1.27.4
or later, git, bash and Python 3.11 or later. The window needs no other library to build; on Linux it uses OpenGL (EGL)
and X11 or Wayland when it runs:

```sh
cargo build --release                         # target/release/capio-tools
cargo build --release --no-default-features   # the commands only, without the window
```

The build makes the manual with `manual/build.py`, which fetches Doxygen: its release on Linux x86_64 and on macOS, and
its sources elsewhere, such as on Linux aarch64, where it builds it (this needs flex and bison 2.7 or later). `DOXYGEN`
names a Doxygen of your own, and `CAPIO_MANUAL_DIR` a manual that is built already. If the manual cannot be built, the
program is built without it and the window opens the manual on the website.

`./package.sh` builds the program and packages it for the system it runs on, in `target/package`: on macOS,
`capio-tools.app` (it needs `rsvg-convert`, from librsvg, for the icon: `brew install librsvg`). Linux is to come.

`packaging/deb.sh` and `packaging/macos.sh` pack the program as the releases do (the second makes a `.dmg`, or the
`.app` alone when its output ends in `.app`).

## Run

```sh
capio-tools
```

A window opens: select a tool. Or start capio-tools from the menu of the applications. The monitor connects to the
servers of a workflow, on other machines too. `capio-tools --help` lists the options.

The window is native, and nothing listens on the network. The manual is packed in the program, and opens in the
browser.

## Development

See [`docs/`](docs/README.md).

## License

MIT. The licenses of the bundled libraries are in `native/licenses.txt`, and of the fonts of the window in
`assets/licenses.txt`.
