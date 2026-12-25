//! The manual of the components, in the browser of the user. The program carries it: it is written
//! to a folder of the cache the first time, and opened there. A build without it links to the
//! website.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::OnceLock;

use serde_json::Value;

use super::store;
use crate::manual;

const WEBSITE: &str = "https://capio.hpc4ai.it/docs/";
/// The page that the manual opens on.
pub const FIRST: &str = "capio/capio_user.html";

/// The folder where the manual is, written there if it is not yet.
fn folder() -> Result<PathBuf, String> {
    static WRITTEN: OnceLock<Result<PathBuf, String>> = OnceLock::new();
    WRITTEN.get_or_init(write).clone()
}

fn write() -> Result<PathBuf, String> {
    let cache = store::cache().ok_or("there is no folder for the cache: HOME is not set")?;
    let folder = cache.join("manual").join(manual::fingerprint());
    let done = folder.join(".complete");
    if done.is_file() {
        return Ok(folder);
    }
    let failed = |error: std::io::Error| {
        format!(
            "the manual cannot be written to {}: {error}",
            folder.display()
        )
    };
    for name in manual::names() {
        let (_, content) = manual::find(name).ok_or("the manual is damaged")?;
        let file = folder.join(name);
        if let Some(parent) = file.parent() {
            std::fs::create_dir_all(parent).map_err(failed)?;
        }
        std::fs::write(&file, content).map_err(failed)?;
    }
    std::fs::write(&done, "").map_err(failed)?;
    // the manuals of the programs built before this one
    if let Ok(entries) = std::fs::read_dir(cache.join("manual")) {
        for entry in entries.flatten().filter(|entry| entry.path() != folder) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
    Ok(folder)
}

/// Open `place`, as `capio/capio_user.html#anchor`, in the browser.
pub fn open(place: &str) -> Result<(), String> {
    if !manual::is_here() {
        browse(&format!("{WEBSITE}{place}"));
        return Ok(());
    }
    let folder = folder()?;
    let (page, anchor) = place.split_once('#').unwrap_or((place, ""));
    let file = folder.join(page);
    if !file.is_file() {
        return Err(format!("The manual has no page {page}."));
    }
    // a browser that is given a file drops the anchor: a page of its own goes there
    let target = if anchor.is_empty() {
        file
    } else {
        let jump = folder.join(".jump.html");
        let address = format!("{page}#{anchor}").replace('"', "%22");
        let text = format!(
            "<!doctype html><meta charset=\"utf-8\"><meta http-equiv=\"refresh\" content=\"0; url={address}\">\
             <a href=\"{address}\">{address}</a>"
        );
        std::fs::write(&jump, text).map_err(|error| error.to_string())?;
        jump
    };
    browse(&target.to_string_lossy());
    Ok(())
}

/// Open an address, or a file, with what the system opens it with.
pub fn browse(address: &str) {
    let web = address.starts_with("https://") || address.starts_with("http://");
    if !web && !address.starts_with('/') {
        return;
    }
    if let Err(error) = open::that_detached(address) {
        eprintln!("cannot open {address}: {error}");
    }
}

/// The place in the manual of an option of the server: in that of the release, or else in that of
/// the development version.
pub fn option(key: &str) -> Option<String> {
    static PLACES: OnceLock<HashMap<String, String>> = OnceLock::new();
    let places = PLACES.get_or_init(|| {
        let mut places = HashMap::new();
        for folder in ["master/capio", "capio"] {
            let Some((_, content)) = manual::find(&format!("{folder}/options.json")) else {
                continue;
            };
            let read: Value = serde_json::from_slice(&content).unwrap_or_default();
            for (key, place) in read.as_object().into_iter().flatten() {
                if let Some(place) = place.as_str() {
                    places.insert(key.clone(), format!("{folder}/{place}"));
                }
            }
        }
        places
    });
    places.get(key).cloned()
}

/// The address of a guide of a component, `name` being as in the folders of the manual.
pub fn guide(name: &str, which: &str) -> String {
    format!("{name}/{name}_{which}.html")
}
