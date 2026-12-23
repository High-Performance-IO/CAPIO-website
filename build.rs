//! Builds the C++ part (`native/`) with CMake, and links it.

use std::env;
use std::path::Path;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=native");
    println!("cargo:rerun-if-env-changed=CAPIO_SOURCE_DIR");

    let mut native = cmake::Config::new("native");
    // always optimised: the debug build of CAPIO-CL also needs protobuf, for its logs
    native.profile("Release").build_target("capio_tools");
    // a local copy of CAPIO, to work on both
    if let Ok(capio) = env::var("CAPIO_SOURCE_DIR") {
        native.define("FETCHCONTENT_SOURCE_DIR_CAPIO", capio);
    }
    let built = native.build().join("build/lib");

    println!("cargo:rustc-link-search=native={}", built.display());
    println!("cargo:rustc-link-lib=static=capio_tools");
    println!("cargo:rustc-link-lib=static=libcapio_cl");
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("musl") {
        // the release is one static file: the C++ library too
        let compiler = env::var("CXX").unwrap_or_else(|_| "g++".into());
        let found = Command::new(compiler)
            .arg("-print-file-name=libstdc++.a")
            .output()
            .expect("a C++ compiler");
        let library = String::from_utf8(found.stdout).expect("a path");
        let folder = Path::new(library.trim()).parent().expect("a folder");
        println!("cargo:rustc-link-search=native={}", folder.display());
        println!("cargo:rustc-link-lib=static=stdc++");
    } else {
        println!("cargo:rustc-link-lib=stdc++");
    }
}
