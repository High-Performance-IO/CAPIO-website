//! The CAPIO servers that run on this machine: the monitor connects as they do, with the settings
//! that they were started with. Linux shows the arguments and the environment of a process to its
//! own user.

use std::ffi::OsString;
use std::fs;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use serde_json::Value;

use crate::config::{CapioConfig, Place};

/// The name of the process of a server.
const SERVER: &str = "capio_server";
/// The hidden command that resolves a configuration in a process of its own: the class of the
/// servers reads the environment.
pub const RESOLVE: &str = "resolve-configuration";
const TOKEN: &str = "capio.control.token";
const TOKEN_DIRECTORY: &str = "capio.discovery.config.fs.token_directory";

/// The processes of the servers of this machine.
pub fn servers() -> Vec<u32> {
    let mut found: Vec<u32> = fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let pid = entry.file_name().to_str()?.parse().ok()?;
            let name = fs::read_to_string(entry.path().join("comm")).ok()?;
            (name.trim_end() == SERVER).then_some(pid)
        })
        .collect();
    found.sort_unstable();
    found
}

/// Where the servers `pids` are, as their own settings say; `token` is used instead of theirs.
pub fn place(pids: &[u32], token: Option<&str>) -> Result<Place> {
    let mut found: Option<Place> = None;
    let mut wrong = None;
    for pid in pids {
        let place = settings_of(*pid, token).and_then(|config| config.place());
        match (place, &found) {
            (Ok(place), Some(other)) if !place.same_servers(other) => bail!(
                "servers of different workflows run on this machine: give the configuration of one \
                 with -c"
            ),
            (Ok(place), None) => found = Some(place),
            (Ok(_), Some(_)) => {}
            (Err(error), _) => {
                wrong = Some(error.context(format!("the {SERVER} with pid {pid}")));
            }
        }
    }
    match (found, wrong) {
        (Some(place), _) => Ok(place),
        (None, Some(error)) => Err(error),
        (None, None) => bail!("no {SERVER} runs on this machine"),
    }
}

/// The configuration that the server `pid` was started with.
fn settings_of(pid: u32, token: Option<&str>) -> Result<CapioConfig> {
    let process = PathBuf::from(format!("/proc/{pid}"));
    let read = |name: &str| {
        let text = fs::read(process.join(name));
        text.map(|text| words(&text))
            .context("it runs as another user: give its configuration with -c")
    };
    let (file, overrides) = arguments(read("cmdline")?.into_iter().skip(1));
    let mut command = Command::new("/proc/self/exe");
    command.env_clear();
    for variable in read("environ")? {
        let bytes = variable.as_bytes();
        if let Some(equals) = bytes.iter().position(|byte| *byte == b'=')
            && bytes.starts_with(b"CAPIO_")
        {
            let (name, value) = (&bytes[..equals], &bytes[equals + 1..]);
            let text = |bytes: &[u8]| OsString::from_vec(bytes.to_vec());
            command.env(text(name), text(value));
        }
    }
    if let Some(file) = file {
        command.arg("--config").arg(seen_by(&process, &file));
    }
    for setting in overrides {
        command.arg("-o").arg(setting);
    }
    let output = command.arg(RESOLVE).output()?;
    if !output.status.success() {
        bail!("{}", String::from_utf8_lossy(&output.stderr).trim());
    }
    let mut values: Value = serde_json::from_slice(&output.stdout)?;
    if let Some(Value::String(directory)) = values.get_mut(TOKEN_DIRECTORY) {
        *directory = seen_by(&process, Path::new(directory))
            .to_string_lossy()
            .into();
    }
    if let Some(token) = token {
        values[TOKEN] = token.into(); // not an argument, which every user of the machine sees
    }
    Ok(CapioConfig::from_reply(values))
}

/// The strings of a list where a NUL ends each.
fn words(text: &[u8]) -> Vec<OsString> {
    let text = text.strip_suffix(b"\0").unwrap_or(text);
    let words = text.split(|byte| *byte == 0);
    words
        .map(|word| OsString::from_vec(word.to_vec()))
        .collect()
}

/// The configuration file and the overrides in the arguments of a server.
fn arguments(mut arguments: impl Iterator<Item = OsString>) -> (Option<PathBuf>, Vec<OsString>) {
    let (mut file, mut overrides) = (None, Vec::new());
    while let Some(argument) = arguments.next() {
        let bytes = argument.as_bytes();
        if bytes == b"-o" || bytes == b"--set" {
            overrides.extend(arguments.next());
        } else if let Some(setting) = bytes.strip_prefix(b"--set=") {
            overrides.push(OsString::from_vec(setting.to_vec()));
        } else if !bytes.starts_with(b"-") {
            file = Some(PathBuf::from(argument));
        }
    }
    (file, overrides)
}

/// `path` as the process sees it, which may have another directory, or be in a container.
fn seen_by(process: &Path, path: &Path) -> PathBuf {
    match path.strip_prefix("/") {
        Ok(rest) => process.join("root").join(rest),
        Err(_) => process.join("cwd").join(path),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_arguments_are_read_as_a_server_does() {
        let line = b"capio_server\0-o\0a=1\0capio.yaml\0--set\0b=x y\0--set=c=\0";
        let (file, overrides) = arguments(words(line).into_iter().skip(1));
        assert_eq!(file, Some("capio.yaml".into()));
        assert_eq!(overrides, ["a=1", "b=x y", "c="]);
        assert_eq!(
            arguments(words(b"capio_server\0").into_iter().skip(1)),
            (None, vec![])
        );
    }

    #[test]
    fn a_path_is_looked_for_where_the_server_runs() {
        let process = Path::new("/proc/7");
        let seen = |path: &str| seen_by(process, Path::new(path));
        assert_eq!(seen("a/capio.yaml"), Path::new("/proc/7/cwd/a/capio.yaml"));
        assert_eq!(
            seen("/etc/capio.yaml"),
            Path::new("/proc/7/root/etc/capio.yaml")
        );
    }

    #[test]
    fn without_a_server_there_is_no_place() {
        let error = place(&[], None).unwrap_err().to_string();
        assert!(error.contains("no capio_server runs"), "{error}");
        // a process that ended meanwhile
        assert!(place(&[u32::MAX], None).is_err());
    }
}
