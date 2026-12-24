# Development of capio-tools

## Native part

Workflow files are validated and written by the CAPIO-CL library. `capio.yaml` is validated and written by the
configuration class of the CAPIO server, which also provides the list of options. Both are compiled into the program from
the versions set in `native/CMakeLists.txt`.

The monitor also takes from CAPIO the codes of the control requests (`capio/common/control.hpp`) and the node in the tailnet
(`TailnetNode`), which uses libtailscale. This is a Go library, so the build needs Go. `native/mtcl_client.cpp` connects with
MTCL. The versions of both are the ones that CAPIO sets.
`native/start_go.hpp` tells how Go starts
in a static program.

## Window

`src/window.rs` shows the page of `src/page` with WebKitGTK. The page asks for data at `capio://localhost`, an address that
exists only in the program: `src/web.rs` answers, and no port is open. The feature `window`, on by default, adds it. A static
program cannot have it, because WebKitGTK is a shared library.

Drafts and the theme are stored in `~/.local/share/capio-tools`. Keys and tokens are not stored.

## Build and tests

```sh
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
cargo clippy --all-targets --no-default-features -- -D warnings
```

The tests need no CAPIO server and no tailnet. `CAPIO_SOURCE_DIR=/path/to/capio` builds with a local copy of CAPIO. The page is plain
HTML, CSS and JavaScript in `src/page`, compiled into the program. A tag `vX.Y.Z` that matches `Cargo.toml` makes a
release.
