//! The manual of the CAPIO components, which `build.rs` packs into the program. A build that
//! could not make it has none, and the window then links to the website.

use std::io::Read;

use flate2::read::GzDecoder;

/// The name of each file, in order, and where it is in `PACKED`.
static INDEX: &[(&str, usize, usize)] = include!(concat!(env!("OUT_DIR"), "/manual.rs"));
/// The files, each one compressed with gzip.
static PACKED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/manual.bin"));

/// Whether this build has the manual.
pub fn is_here() -> bool {
    !INDEX.is_empty()
}

/// The names of the files, in order.
#[cfg_attr(not(feature = "window"), allow(dead_code))]
pub fn names() -> impl Iterator<Item = &'static str> {
    INDEX.iter().map(|(name, ..)| *name)
}

/// What tells this manual from another: the folder it is written to is named so.
#[cfg_attr(not(feature = "window"), allow(dead_code))]
pub fn fingerprint() -> String {
    // FNV-1a of the names and of the packed files
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let names = INDEX.iter().flat_map(|(name, ..)| name.bytes());
    for byte in names.chain(PACKED.iter().copied()) {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
    }
    format!("{}-{hash:016x}", env!("CARGO_PKG_VERSION"))
}

/// The type of the file `name`, and its content.
pub fn find(name: &str) -> Option<(&'static str, Vec<u8>)> {
    let at = INDEX.binary_search_by(|(known, ..)| (*known).cmp(name));
    let (name, start, end) = INDEX[at.ok()?];
    let mut content = Vec::new();
    let mut packed = GzDecoder::new(&PACKED[start..end]);
    packed.read_to_end(&mut content).ok()?;
    Some((kind(name), content))
}

fn kind(name: &str) -> &'static str {
    match name.rsplit('.').next() {
        Some("html") => "text/html; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("js") => "text/javascript; charset=utf-8",
        Some("json") => "application/json",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_file_is_found_by_its_name() {
        for (name, ..) in INDEX {
            let (_, content) = find(name).expect("a file of the index");
            assert!(!content.starts_with(&[0x1f, 0x8b]), "{name} is packed");
        }
        assert!(find("../Cargo.toml").is_none());
        assert!(find("").is_none());
    }

    #[test]
    fn the_page_knows_what_each_file_is() {
        assert_eq!(kind("master/index.html"), "text/html; charset=utf-8");
        assert_eq!(kind("search/search.js"), "text/javascript; charset=utf-8");
        assert_eq!(kind("LICENSE"), "application/octet-stream");
    }
}
