//! The window that asks where CAPIO is, when no server runs on this machine: the path of
//! `capio_server` and of the configuration of the workflow, which tells where the servers listen.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use crate::console::LineEdit;

/// What the window asks.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Field {
    #[default]
    Server,
    Config,
}

/// The state of the window.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Locate {
    pub server: LineEdit,
    pub config: LineEdit,
    pub field: Field,
    /// The paths that the word typed can become.
    pub candidates: Vec<String>,
    /// Whether the configuration is being read, or the server started.
    pub busy: bool,
    /// What came of it: what the monitor waits for, or what is wrong.
    pub result: Option<Result<String, String>>,
}

impl Locate {
    /// The window, with the paths that can be guessed filled in.
    pub fn guess() -> Locate {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let server = std::env::split_paths(&path)
            .map(|directory| directory.join("capio_server"))
            .find(|file| is_program(file));
        let config = std::env::current_dir()
            .map(|here| here.join("capio.yaml"))
            .ok()
            .filter(|file| file.is_file());
        let mut locate = Locate::default();
        if let Some(server) = server {
            locate.server.set(&server.to_string_lossy());
            locate.field = Field::Config;
        }
        if let Some(config) = config {
            locate.config.set(&config.to_string_lossy());
        }
        locate
    }

    pub fn line(&mut self) -> &mut LineEdit {
        match self.field {
            Field::Server => &mut self.server,
            Field::Config => &mut self.config,
        }
    }

    pub fn switch(&mut self) {
        self.field = match self.field {
            Field::Server => Field::Config,
            Field::Config => Field::Server,
        };
        self.candidates.clear();
    }

    /// Complete the path typed, as a shell does. When there is nothing to add to a path that is
    /// whole, go to the other field.
    pub fn complete(&mut self) {
        let text = self.line().text();
        let (completed, candidates) = complete(&text, self.field);
        if completed == text && expand(&text).is_file() {
            self.switch();
            return;
        }
        self.line().set(&completed);
        self.candidates = if candidates.len() > 1 {
            candidates
        } else {
            Vec::new()
        };
    }

    /// The two paths, or what is wrong with them.
    pub fn paths(&self) -> Result<(PathBuf, PathBuf), String> {
        let read = |line: &LineEdit, what: &str| {
            let text = line.text().trim().to_string();
            match expand(&text) {
                _ if text.is_empty() => Err(format!("Give the path of {what}")),
                path if !path.exists() => Err(format!("There is no {text}")),
                path if path.is_dir() => Err(format!("{text} is a directory: give a file")),
                path => Ok(path),
            }
        };
        let server = read(&self.server, "capio_server")?;
        if !is_program(&server) {
            return Err(format!("{} is not a program", server.display()));
        }
        Ok((server, read(&self.config, "the configuration")?))
    }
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
fn complete(text: &str, field: Field) -> (String, Vec<String>) {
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
        let mut locate = Locate::default();
        let mut wrong = |server: &str, config: &str| {
            locate.server.set(server);
            locate.config.set(config);
            locate.paths().unwrap_err()
        };
        let (good, yaml) = (
            format!("{root}/build/capio_server"),
            format!("{root}/one.yaml"),
        );
        assert!(wrong("", &yaml).contains("capio_server"));
        assert!(wrong(&format!("{root}/nope"), &yaml).contains("There is no"));
        assert!(wrong(&format!("{root}/build"), &yaml).contains("directory"));
        assert!(wrong(&format!("{root}/build/notes"), &yaml).contains("not a program"));
        assert!(wrong(&good, "").contains("configuration"));
        locate.config.set(&yaml);
        assert_eq!(locate.paths(), Ok((good.into(), yaml.into())));
    }

    #[test]
    fn a_whole_path_goes_to_the_other_field() {
        let (_dir, root) = place();
        let mut locate = Locate::default();
        locate.server.set(&format!("{root}/build/cap"));
        locate.complete();
        assert_eq!(locate.server.text(), format!("{root}/build/capio_server"));
        assert_eq!(locate.field, Field::Server);
        locate.complete();
        assert_eq!(locate.field, Field::Config);
    }
}
