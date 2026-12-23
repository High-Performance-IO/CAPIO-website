# Development of capio-tools {#tools_development}

## Native part

Workflow files are validated and written by the CAPIO-CL library. `capio.yaml` is validated and written by the
configuration class of the CAPIO server, which also provides the list of options. Both are compiled into the program from
the versions set in `native/CMakeLists.txt`.

Drafts are stored in the browser. Keys and tokens are not stored.

## Build and tests

```sh
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
```

The tests need no CAPIO server. `CAPIO_SOURCE_DIR=/path/to/capio` builds with a local copy of CAPIO. The page is plain
HTML, CSS and JavaScript in `src/page`, compiled into the program. A tag `vX.Y.Z` that matches `Cargo.toml` makes a
release.
