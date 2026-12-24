//! The path of the configuration of a workflow, which the page asks for when it does not know where
//! the servers are: the one that can be guessed, its completion, and the check of what was typed.

use std::fs;
use std::path::{Path, PathBuf};

/// The configuration to start with: `capio.yaml` in the directory where the monitor was started.
pub fn guess() -> Option<PathBuf> {
    let file = std::env::current_dir().ok()?.join("capio.yaml");
    file.is_file().then_some(file)
}

/// The path that the user typed, or what is wrong with it.
pub fn check(text: &str) -> Result<PathBuf, String> {
    let text = text.trim();
    match expand(text) {
        _ if text.is_empty() => Err("Give the path of the configuration.".into()),
        path if !path.exists() => Err(format!("There is no {text}.")),
        path if path.is_dir() => Err(format!("{text} is a directory: give a file.")),
        path => Ok(path),
    }
}

/// `text` as a path, with the home directory for `~`.
fn expand(text: &str) -> PathBuf {
    match (text.strip_prefix('~'), std::env::var_os("HOME")) {
        (Some(rest), Some(home)) if rest.is_empty() || rest.starts_with('/') => {
            Path::new(&home).join(rest.trim_start_matches('/'))
        }
        _ => PathBuf::from(text),
    }
}

/// `text` completed as far as the paths that start with it agree, and those paths. Only
/// directories and YAML files are offered.
pub fn complete(text: &str) -> (String, Vec<String>) {
    let start = text.rfind('/').map_or(0, |slash| slash + 1);
    let (directory, name) = text.split_at(start);
    let place = if directory.is_empty() {
        PathBuf::from(".")
    } else {
        expand(directory)
    };
    let mut names: Vec<String> = fs::read_dir(place)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let found = entry.file_name().into_string().ok()?;
            let hidden = found.starts_with('.') && !name.starts_with('.');
            if hidden || !found.starts_with(name) {
                return None;
            }
            let path = entry.path();
            if path.is_dir() {
                return Some(found + "/");
            }
            let fits = found.ends_with(".yaml") || found.ends_with(".yml");
            fits.then_some(found)
        })
        .collect();
    names.sort();
    let mut common = match names.first() {
        Some(first) => first.clone(),
        None => return (text.to_string(), names),
    };
    for other in &names {
        while !other.starts_with(&common) {
            common.pop();
        }
    }
    (format!("{directory}{common}"), names)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place() -> (tempfile::TempDir, String) {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("build")).unwrap();
        for file in [
            "build/notes",
            "build/w.yaml",
            "one.yaml",
            "one-b.yml",
            "x.json",
        ] {
            fs::write(dir.path().join(file), "").unwrap();
        }
        let root = dir.path().to_str().unwrap().to_string();
        (dir, root)
    }

    #[test]
    fn a_path_is_completed_with_directories_and_configurations() {
        let (_dir, root) = place();
        let completed = |text: &str| complete(&format!("{root}/{text}")).0;
        assert_eq!(completed("b"), format!("{root}/build/"));
        assert_eq!(completed("build/"), format!("{root}/build/w.yaml")); // not the notes
        assert_eq!(completed("zzz"), format!("{root}/zzz"));
        let (text, candidates) = complete(&format!("{root}/o"));
        assert_eq!(text, format!("{root}/one"));
        assert_eq!(candidates, vec!["one-b.yml", "one.yaml"]);
    }

    #[test]
    fn a_path_is_checked_before_it_is_used() {
        let (_dir, root) = place();
        assert!(check(" ").unwrap_err().contains("configuration"));
        assert!(
            check(&format!("{root}/nope"))
                .unwrap_err()
                .contains("There is no")
        );
        assert!(
            check(&format!("{root}/build"))
                .unwrap_err()
                .contains("directory")
        );
        let yaml = format!("{root}/one.yaml");
        assert_eq!(check(&yaml), Ok(yaml.into()));
    }
}
