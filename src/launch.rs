//! Starting a server on this machine, when the user asks for it in the window that looks for CAPIO.
//!
//! The server does not belong to the monitor: it has its own process group and writes to a file,
//! so it goes on when the monitor quits.

use std::fs::{self, DirBuilder, File, OpenOptions};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use anyhow::{Context, Result, bail};

use crate::discover::Instance;

/// What a server is started with, whatever its configuration says: the monitor needs it.
pub const CONTROL_ON: &str = "capio.control.enabled=true";

/// A server that the monitor started.
#[derive(Debug)]
pub struct Launched {
    child: Child,
    /// The file that takes its output.
    pub log: PathBuf,
}

/// Start `server` with `config`, in the directory of `config`: the paths in it may be relative.
/// Its output goes to a new file in `logs`. Refused when one of `instances` runs already: two
/// servers of a workflow on a machine break each other.
pub fn launch(
    server: &Path,
    config: &Path,
    logs: &Path,
    instances: &[Instance],
) -> Result<Launched> {
    if let Some(instance) = instances.first() {
        let pid = instance.pid.map(|pid| format!(" (pid {pid})"));
        bail!(
            "a capio_server runs here already{}: stop it before starting another",
            pid.unwrap_or_default()
        );
    }
    let server = std::path::absolute(server)?;
    let config = std::path::absolute(config)?;
    let (log, output) = new_log(logs)?;
    let child = Command::new(&server)
        .args(["-o", CONTROL_ON])
        .arg(&config)
        .current_dir(config.parent().unwrap_or(Path::new("/")))
        .stdin(Stdio::null())
        .stdout(output.try_clone()?)
        .stderr(output)
        .process_group(0) // the Ctrl-C of this terminal is not for it
        .spawn()
        .with_context(|| format!("cannot start {}", server.display()))?;
    Ok(Launched { child, log })
}

impl Launched {
    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    /// Wait for the server to stop: how it did, and the last it said.
    pub fn wait(mut self) -> String {
        let pid = self.pid();
        let how = match self.child.wait() {
            Ok(status) => status.to_string(),
            Err(error) => error.to_string(),
        };
        let output = fs::read(&self.log).unwrap_or_default();
        let said = last_lines(&String::from_utf8_lossy(&output), 2);
        let log = self.log.display();
        format!("capio_server (pid {pid}) stopped, {how}. Its output is in {log}\n{said}")
            .trim_end()
            .to_string()
    }
}

/// Where the output of the servers goes: `$XDG_STATE_HOME/capio-monitor`.
pub fn log_directory() -> PathBuf {
    let state = std::env::var_os("XDG_STATE_HOME").map(PathBuf::from);
    let home = || std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state"));
    state
        .filter(|path| path.is_absolute())
        .or_else(home)
        .unwrap_or_else(std::env::temp_dir)
        .join("capio-monitor")
}

/// A file that was not there, which only the user can read.
fn new_log(directory: &Path) -> Result<(PathBuf, File)> {
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(directory)
        .with_context(|| format!("cannot create {}", directory.display()))?;
    let time = chrono::Local::now().format("%Y%m%d-%H%M%S%.3f");
    let path = directory.join(format!("capio_server-{time}.log"));
    let file = OpenOptions::new()
        .append(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)
        .with_context(|| format!("cannot write {}", path.display()))?;
    Ok((path, file))
}

/// The last `count` lines of `text` that say something, without the colours of the terminal and
/// what the logger of CAPIO puts first: `[server <node>] <time>(<workflow>) | <function> | `.
fn last_lines(text: &str, count: usize) -> String {
    let mut plain = String::new();
    let mut characters = text.chars().peekable();
    while let Some(c) = characters.next() {
        if c == '\x1b' && characters.peek() == Some(&'[') {
            characters.next();
            // the sequence ends with its first letter
            characters.find(|c| ('@'..='~').contains(c));
        } else if c == '\n' || !c.is_control() {
            plain.push(c);
        }
    }
    let message = |line| match str::splitn(line, 3, " | ").collect::<Vec<_>>()[..] {
        [first, _, message] if first.starts_with("[server ") => message,
        _ => line,
    };
    let lines = plain.lines().map(message);
    let lines: Vec<&str> = lines.filter(|line| !line.trim().is_empty()).collect();
    lines[lines.len().saturating_sub(count)..].join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn a_server_starts_beside_its_configuration_and_its_end_is_told() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let (server, config) = (root.join("program"), root.join("wf/capio.yaml"));
        fs::create_dir(root.join("wf")).unwrap();
        fs::write(&config, "").unwrap();
        let script =
            "#!/bin/sh\npwd\necho \"$@\"\nprintf '\\033[1;31mno port\\033[0m\\n' >&2\nexit 3";
        fs::write(&server, script).unwrap();
        fs::set_permissions(&server, fs::Permissions::from_mode(0o755)).unwrap();
        let logs = root.join("state/logs");
        // another test may fork while the script was open for writing: it cannot run then
        let launched = (0..50)
            .find_map(|_| {
                std::thread::sleep(std::time::Duration::from_millis(10));
                launch(&server, &config, &logs, &[]).ok()
            })
            .unwrap();
        let log = launched.log.clone();
        let end = launched.wait();
        assert!(end.contains("exit status: 3"), "{end}");
        let arguments = format!("-o {CONTROL_ON} {}", config.display());
        let said = format!("{}\n{arguments}\nno port", root.join("wf").display());
        assert!(end.ends_with("\nno port"), "{end}");
        let output = fs::read_to_string(&log).unwrap();
        assert_eq!(last_lines(&output, 9), said);
        assert_eq!(
            fs::metadata(log).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    #[test]
    fn a_second_server_is_refused() {
        let running = Instance {
            pid: Some(7),
            socket: None,
        };
        let none = Path::new("/nonexistent");
        let error = launch(none, none, none, &[running])
            .unwrap_err()
            .to_string();
        assert!(error.contains("pid 7"), "{error}");
    }

    #[test]
    fn the_end_of_an_output_is_plain_text() {
        assert_eq!(last_lines("a\n\n\x1b[1;34mb\x1b[0m\r\n c \n", 2), "b\n c ");
        assert_eq!(last_lines("", 3), "");
        let logged = "[server a] 2026-12-22 19:35:20(wf) | main       | \x1b[1;31mno a | b\x1b[0m";
        assert_eq!(last_lines(logged, 1), "no a | b");
    }
}
