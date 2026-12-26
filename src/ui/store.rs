//! What the window keeps between two runs: the draft of the workflow and the theme. Keys and tokens
//! are not kept.

use std::path::PathBuf;

/// Where the program keeps its data: `~/Library/Application Support/capio-tools` on macOS, else
/// `$XDG_DATA_HOME/capio-tools` or `~/.local/share/capio-tools`.
pub fn folder() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    if cfg!(target_os = "macos") {
        return Some(home?.join("Library/Application Support/capio-tools"));
    }
    let given = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    let base = given.filter(|folder| folder.is_absolute());
    Some(
        base.or_else(|| Some(home?.join(".local/share")))?
            .join("capio-tools"),
    )
}

/// Where the program keeps what it can make again: `~/Library/Caches/capio-tools` on macOS, else
/// `$XDG_CACHE_HOME/capio-tools` or `~/.cache/capio-tools`.
pub fn cache() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    if cfg!(target_os = "macos") {
        return Some(home?.join("Library/Caches/capio-tools"));
    }
    let given = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from);
    let base = given.filter(|folder| folder.is_absolute());
    Some(
        base.or_else(|| Some(home?.join(".cache")))?
            .join("capio-tools"),
    )
}

pub fn read(name: &str) -> Option<String> {
    std::fs::read_to_string(folder()?.join(name)).ok()
}

/// Keep `text` as `name`. What cannot be written is lost with the window, and nothing else breaks.
pub fn write(name: &str, text: &str) {
    let Some(folder) = folder() else {
        return;
    };
    let written = std::fs::create_dir_all(&folder).and_then(|()| {
        let file = folder.join(name);
        let next = folder.join(format!(".{name}.new"));
        std::fs::write(&next, text)?;
        std::fs::rename(next, file)
    });
    if let Err(error) = written {
        eprintln!("cannot keep {name}: {error}");
    }
}

pub fn remove(name: &str) {
    if let Some(folder) = folder() {
        let _ = std::fs::remove_file(folder.join(name));
    }
}
