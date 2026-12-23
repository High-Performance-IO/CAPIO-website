//! Builds the C++ part (`native/`) with CMake, and links it. Packs the manual into the program, if
//! `CAPIO_MANUAL_DIR` says where `manual/build.py` wrote it.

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

/// Write the files of the manual, compressed, one after the other in `manual.bin`, and where each
/// one is in `manual.rs`. Files with the same content, as the two manuals have, are written once.
fn pack_manual() {
    println!("cargo:rerun-if-env-changed=CAPIO_MANUAL_DIR");
    let out = PathBuf::from(env::var("OUT_DIR").expect("a folder"));
    let mut files = Vec::new();
    if let Some(folder) = env::var_os("CAPIO_MANUAL_DIR").filter(|folder| !folder.is_empty()) {
        let folder = PathBuf::from(folder);
        println!("cargo:rerun-if-changed={}", folder.display());
        assert!(
            folder.join("index.html").is_file(),
            "CAPIO_MANUAL_DIR has no index.html: run manual/build.py, and give the full path"
        );
        list(&folder, "", &mut files);
    }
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
