//! The paths of `capio_server` and of the configuration of a workflow, which the page asks for when
//! no server runs on this machine: the ones that can be guessed, their completion, and the check of
//! what the user typed.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use serde::Deserialize;

/// Which of the two paths is typed.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Field {
    /// The program `capio_server`.
    Server,
    /// The configuration, a YAML file.
    Config,
}

/// The two paths, when they can be guessed: `capio_server` on the `PATH`, and `capio.yaml` in the
/// directory where the monitor was started.
pub fn guess() -> (Option<PathBuf>, Option<PathBuf>) {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let server = std::env::split_paths(&path)
        .map(|directory| directory.join("capio_server"))
        .find(|file| is_program(file));
    let config = std::env::current_dir()
        .map(|here| here.join("capio.yaml"))
        .ok()
        .filter(|file| file.is_file());
    (server, config)
}

/// The two paths as the user typed them, or what is wrong with them.
pub fn check(server: &str, config: &str) -> Result<(PathBuf, PathBuf), String> {
    let read = |text: &str, what: &str| {
        let text = text.trim();
        match expand(text) {
            _ if text.is_empty() => Err(format!("Give the path of {what}.")),
            path if !path.exists() => Err(format!("There is no {text}.")),
            path if path.is_dir() => Err(format!("{text} is a directory: give a file.")),
            path => Ok(path),
        }
    };
    let server = read(server, "capio_server")?;
    if !is_program(&server) {
        return Err(format!("{} is not a program.", server.display()));
    }
    Ok((server, read(config, "the configuration")?))
}

fn is_program(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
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

/// `text` completed as far as the paths that start with it agree, and those paths. Only what
/// `field` can take is offered: directories, and programs or YAML files.
pub fn complete(text: &str, field: Field) -> (String, Vec<String>) {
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
            let fits = match field {
                Field::Server => is_program(&path),
                Field::Config => found.ends_with(".yaml") || found.ends_with(".yml"),
            };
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
            "build/capio_server",
            "build/notes",
            "one.yaml",
            "one-b.yml",
            "x.json",
        ] {
            fs::write(dir.path().join(file), "").unwrap();
        }
        let server = dir.path().join("build/capio_server");
        fs::set_permissions(&server, fs::Permissions::from_mode(0o755)).unwrap();
        let root = dir.path().to_str().unwrap().to_string();
        (dir, root)
    }

    #[test]
    fn a_path_is_completed_with_what_its_field_takes() {
        let (_dir, root) = place();
        let server = |text: &str| complete(&format!("{root}/{text}"), Field::Server).0;
        assert_eq!(server("b"), format!("{root}/build/"));
        assert_eq!(server("build/"), format!("{root}/build/capio_server")); // not the notes
        assert_eq!(server("zzz"), format!("{root}/zzz"));
        let (text, candidates) = complete(&format!("{root}/o"), Field::Config);
        assert_eq!(text, format!("{root}/one"));
        assert_eq!(candidates, vec!["one-b.yml", "one.yaml"]);
    }

    #[test]
    fn the_paths_are_checked_before_they_are_used() {
        let (_dir, root) = place();
        let wrong = |server: &str, config: &str| check(server, config).unwrap_err();
        let good = format!("{root}/build/capio_server");
        let yaml = format!("{root}/one.yaml");
        assert!(wrong("", &yaml).contains("capio_server"));
        assert!(wrong(&format!("{root}/nope"), &yaml).contains("There is no"));
        assert!(wrong(&format!("{root}/build"), &yaml).contains("directory"));
        assert!(wrong(&format!("{root}/build/notes"), &yaml).contains("not a program"));
        assert!(wrong(&good, "").contains("configuration"));
        assert_eq!(check(&good, &yaml), Ok((good.into(), yaml.into())));
    }
}
