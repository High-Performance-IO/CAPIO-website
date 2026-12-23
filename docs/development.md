# Development of capio-tools

## Native part

Workflow files are validated and written by the CAPIO-CL library. `capio.yaml` is validated and written by the
configuration class of the CAPIO server, which also provides the list of options. Both are compiled into the program from
the versions set in `native/CMakeLists.txt`.

The monitor also takes from CAPIO the codes of the control requests (`capio/common/control.hpp`) and the node in the tailnet
(`TailnetNode`), which uses libtailscale. This is a Go library, so the build needs Go. `native/mtcl_client.cpp` connects with
MTCL. The versions of both are the ones that CAPIO sets. The
build stops if CAPIO has a control request that `native/monitor.cpp` does not list. `native/start_go.hpp` tells how Go starts
in a static program.

Drafts are stored in the browser. Keys and tokens are not stored.

## Build and tests

```sh
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
```

The tests need no CAPIO server and no tailnet. `CAPIO_SOURCE_DIR=/path/to/capio` builds with a local copy of CAPIO. The page is plain
HTML, CSS and JavaScript in `src/page`, compiled into the program. A tag `vX.Y.Z` that matches `Cargo.toml` makes a
release.
