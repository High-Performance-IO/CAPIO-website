# capio-tools

Tools for [CAPIO](https://github.com/High-Performance-IO/capio), in one program with a web page:

- **Monitor:** shows and controls the servers of a running workflow ([guide](docs/monitor.md)).
- **CAPIO-CL:** creates and edits the [CAPIO-CL](https://github.com/High-Performance-IO/CAPIO-CL)
  file of a workflow. Files of older versions are upgraded when opened.
- **CAPIO configuration:** creates and edits the configuration file of `capio_server`, `capio.yaml`.

Additional CAPIO documentation:

- [Tailnet](docs/tailnet.md): running CAPIO across sites, and the setup script of the Headscale server
- [Upgrading and known limitations](docs/limitations.md)

![The CAPIO-CL tool](docs/workflow.png)

## Install

Download the static binary for Linux (x86_64 or aarch64) from the
[releases](https://github.com/High-Performance-IO/capio-tools/releases), or build it with Rust 1.88 or later, CMake 3.18
or later, a C++17 compiler, git and bash:

```sh
cargo build --release   # target/release/capio-tools
```

## Run

```sh
capio-tools
```

Open the printed link and select a tool from the **Tools** menu. Only the monitor requires a CAPIO server.
`capio-tools --help` lists the options.

By default the page is served on the local machine only. For remote access, use `ssh -L 7780:127.0.0.1:7780 <host>` and the same link. With
`-l 0.0.0.0:7780` it listens on the network without encryption: anyone with the link can release applications and read files.

## How the files are written

Workflow files are validated and written by the CAPIO-CL library. `capio.yaml` is validated and written by the
configuration class of the CAPIO server, which also provides the list of options. Both are compiled into the program from
the versions set in `native/CMakeLists.txt`.

Drafts are stored in the browser. Keys and tokens are not stored.

## Development

```sh
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
```

The tests need no CAPIO server. `CAPIO_SOURCE_DIR=/path/to/capio` builds with a local copy of CAPIO. The page is plain
HTML, CSS and JavaScript in `src/page`, compiled into the program. A tag `vX.Y.Z` that matches `Cargo.toml` makes a
release.

## License

MIT. The licenses of the bundled libraries are in `src/page/vendor/licenses.txt` and `native/licenses.txt`.
