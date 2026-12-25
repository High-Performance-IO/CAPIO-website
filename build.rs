//! Builds the C++ part (`native/`) with CMake, and links it. Builds the manual and packs it into the
//! program. `CAPIO_MANUAL_DIR` gives a manual that is built already, or none if it is empty.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

fn main() {
    pack_manual();
    println!("cargo:rerun-if-changed=native");
    println!("cargo:rerun-if-env-changed=CAPIO_SOURCE_DIR");

    let mut native = cmake::Config::new("native");
    // always optimised: the debug build of CAPIO-CL also needs protobuf, for its logs
    native.profile("Release").build_target("capio_tools");
    native.define("CAPIO_TOOLS_MONITOR", "ON");
    // a local copy of CAPIO, to work on both
    if let Ok(capio) = env::var("CAPIO_SOURCE_DIR") {
        println!("cargo:rerun-if-changed={capio}/capio/common");
        println!("cargo:rerun-if-changed={capio}/capio/server");
        native.define("FETCHCONTENT_SOURCE_DIR_CAPIO", capio);
    }
    let built = native.build().join("build/lib");

    println!("cargo:rustc-link-search=native={}", built.display());
    println!("cargo:rustc-link-lib=static=capio_tools");
    println!("cargo:rustc-link-lib=static=libcapio_cl");
    println!("cargo:rustc-link-lib=static=tailscale");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        // Go asks the system for its certificates and its resolver; the C++ library is that of clang
        println!("cargo:rustc-link-lib=framework=CoreFoundation");
        println!("cargo:rustc-link-lib=framework=Security");
        println!("cargo:rustc-link-lib=resolv");
        println!("cargo:rustc-link-lib=c++");
        return;
    }
    // the linker may not drop the section that starts Go, which start_go.cpp finds by its name
    println!("cargo:rustc-link-arg=-Wl,-z,nostart-stop-gc");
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

/// Write the files of the manual, compressed, one after the other in `manual.bin`, and where each
/// one is in `manual.rs`. Files with the same content, as the two manuals have, are written once.
fn pack_manual() {
    println!("cargo:rerun-if-env-changed=CAPIO_MANUAL_DIR");
    let out = PathBuf::from(env::var("OUT_DIR").expect("a folder"));
    let mut files = Vec::new();
    let folder = match env::var_os("CAPIO_MANUAL_DIR") {
        Some(folder) if folder.is_empty() => None,
        Some(folder) => {
            println!("cargo:rerun-if-changed={}", Path::new(&folder).display());
            Some(PathBuf::from(folder))
        }
        None => build_manual(),
    };
    if let Some(folder) = folder {
        assert!(
            folder.join("capio/nav.json").is_file(),
            "CAPIO_MANUAL_DIR has no capio/nav.json: run manual/build.py, and give the full path"
        );
        list(&folder, "", &mut files);
    }
    // the browser shows the manual as Doxygen wrote it: all but what only Doxygen reads
    let unused = |name: &str| {
        ["doxygen_crawl.html", ".map", ".md5"]
            .iter()
            .any(|end| name.ends_with(end))
    };
    files.retain(|(name, _)| !unused(name));
    files.sort();

    let mut packed = Vec::new();
    let mut known = HashMap::new();
    let mut index = String::from("&[\n");
    for (name, path) in files {
        let content = fs::read(path).expect("a file of the manual");
        let (start, end) = *known.entry(content).or_insert_with_key(|content| {
            let start = packed.len();
            let mut encoder =
                flate2::write::GzEncoder::new(&mut packed, flate2::Compression::best());
            encoder.write_all(content).expect("memory");
            encoder.finish().expect("memory");
            (start, packed.len())
        });
        index += &format!("({name:?}, {start}, {end}),\n");
    }
    fs::write(out.join("manual.bin"), packed).expect("the manual is written");
    fs::write(out.join("manual.rs"), index + "]").expect("the index is written");
}

/// The manual that `manual/build.py` writes, built if it is missing or older than its pages. A
/// machine that cannot build it (no network, no Python 3.11) gets a program without it.
fn build_manual() -> Option<PathBuf> {
    println!("cargo:rerun-if-changed=manual");
    let root = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("a folder"));
    let folder = root.join("target/manual/html");
    let time = |path: &Path| fs::metadata(path).and_then(|data| data.modified()).ok();
    let mut pages = Vec::new();
    list(&root.join("manual"), "", &mut pages);
    let changed = pages.iter().filter_map(|(_, path)| time(path)).max();
    if time(&folder.join("capio/nav.json")) >= changed {
        return Some(folder);
    }
    let failure = match Command::new("python3")
        .arg(root.join("manual/build.py"))
        .output()
    {
        Ok(run) if run.status.success() => return Some(folder),
        Ok(run) => String::from_utf8_lossy(&run.stderr).trim().to_string(),
        Err(error) => error.to_string(),
    };
    let reason = failure.lines().last().unwrap_or("unknown error");
    println!("cargo:warning=the program will not contain the manual: {reason}");
    println!("cargo:warning=run manual/build.py to see why, then build again");
    None
}

/// Add the files of `folder` to `files`, with their names from the root of the manual.
fn list(folder: &Path, prefix: &str, files: &mut Vec<(String, PathBuf)>) {
    for entry in fs::read_dir(folder).expect("a folder of the manual") {
        let entry = entry.expect("a file of the manual");
        let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
        if entry.path().is_dir() {
            list(&entry.path(), &format!("{name}/"), files);
        } else {
            files.push((name, entry.path()));
        }
    }
}
