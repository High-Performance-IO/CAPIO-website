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

The window is native, drawn with egui (eframe, with OpenGL), on Linux and macOS. `src/window.rs` opens it and
`src/ui/` draws it: `mod.rs` has the state and the actions, and one file each for the views (`home.rs`, `monitor.rs`,
`network.rs`, `tailnet.rs`, `traffic.rs`, `details.rs`), the tools (`workflow.rs`, `settings.rs`), and their parts
(`table.rs`, `charts.rs`, `canvas.rs`, `reply.rs`, `fmt.rs`). `style.rs` has the look: the fonts (Inter, in
`assets/fonts`), the colours of the light and the dark theme, the cards, the page headers and the side bar. The views read `src/dashboard.rs` directly: each frame
takes the sections of the state that changed, and the dashboard asks for a new frame when one does. What blocks, such as
a request to a server, runs in a thread, which sends its answer back.

The manual is packed in the program. `src/ui/docs.rs` writes it once in the cache folder (`~/.cache/capio-tools` or
`~/Library/Caches/capio-tools`) and opens its pages in the browser. A build without it opens the website.

The feature `window`, on by default, adds it. A static program cannot have it, because it loads OpenGL when it runs.

Drafts and the theme are stored in `~/.local/share/capio-tools`, or `~/Library/Application Support/capio-tools` on
macOS. Keys and tokens are not stored.

On macOS, `native/darwin/` gives CAPIO what it takes from Linux (`off64_t`, `<syscall.h>`), and Go starts with the
program instead of from `start_go`. Local servers are found through `/proc`, so only on Linux.
`native/patch_mtcl.cmake` keeps a mutex of MTCL alive at the exit: macOS aborts a program that locks a destroyed one.
The tailnet node of CAPIO discards the logs of libtailscale: `native/monitor.cmake` builds it with
`tailscale_set_logfd` renamed to `capio_tools_tailscale_set_logfd`, which sends them to a pipe, and the window shows
them while the monitor joins the tailnet.

The icon of the application is `assets/icons/app.svg`: the window uses it, `packaging/deb.sh` installs it for the
desktop of Linux, and `packaging/macos.sh` makes the `.icns` of `capio-tools.app` from it.

## Build and tests

```sh
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
cargo clippy --all-targets --no-default-features -- -D warnings
```

The tests need no CAPIO server and no tailnet. `CAPIO_SOURCE_DIR=/path/to/capio` builds with a local copy of CAPIO. A tag `vX.Y.Z` that matches `Cargo.toml` makes a
release.
