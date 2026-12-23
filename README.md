# capio-tools

Tools for [CAPIO](https://github.com/High-Performance-IO/capio), in one program with a web page:

- **Monitor:** watch and steer the servers of a running workflow ([guide](docs/monitor.md)).
- **CAPIO-CL:** describe a workflow in a form, and get its [CAPIO-CL](https://github.com/High-Performance-IO/CAPIO-CL)
  file. It also opens the files of older versions, and upgrades them.
- **CAPIO configuration:** choose the settings of `capio_server` step by step, and get its `capio.yaml`.

It also has a [guide to the tailnet](docs/tailnet.md), to run CAPIO across sites, with a script that sets up its Headscale
server, and the page on [upgrading from CAPIO 1.0 and the known limitations of CAPIO](docs/limitations.md).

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

Open the link that it prints, and choose a tool from the menu at the top right. Only the monitor needs a CAPIO server. `capio-tools --help` lists every option.

The page is for this machine only. From another one, use `ssh -L 7780:127.0.0.1:7780 the-machine` and the same link. With
`-l 0.0.0.0:7780` it listens on the network, without encryption: anyone who has the link can release apps and read files.

## How the files are written

The page only collects what you choose. CAPIO-CL itself checks a workflow and writes its file, and the configuration class
of the CAPIO server does the same for `capio.yaml`, with its own list of options. Both are compiled into the program, from
the versions named in `native/CMakeLists.txt`.

A draft stays in the browser until you download it. The keys and tokens of a configuration are not kept there.

## Development

```sh
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
```

The tests need no CAPIO server. `CAPIO_SOURCE_DIR=/path/to/capio` builds with a local copy of CAPIO. The page is plain
HTML, CSS and JavaScript in `src/page`, compiled into the program. A tag `vX.Y.Z` that matches `Cargo.toml` makes a
release.

## License

MIT. The licenses of the bundled libraries are in `src/page/vendor/licenses.txt` and `native/licenses.txt`.
