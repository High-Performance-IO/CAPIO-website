//! The CAPIO servers that run on this machine, and the control socket each one listens on.
//!
//! No configuration file is read for this: the monitor looks at the processes. Linux tells which
//! sockets a process has open, so a server is found wherever its socket is.

use std::fs;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::protocol::Endpoint;

/// The name of the process of a server.
const SERVER: &str = "capio_server";
/// Where a server puts its socket when its configuration does not say.
const DEFAULT_PLACE: (&str, &str) = ("/tmp", "capio_control_");

/// A server that runs here.
#[derive(Clone, Debug, PartialEq)]
pub struct Instance {
    /// Its process; none when only its socket shows, as for a server in a container.
    pub pid: Option<u32>,
    /// Its control socket; none when its control service is off.
    pub socket: Option<PathBuf>,
}

/// Every server that runs here.
pub fn instances() -> Vec<Instance> {
    let mut found = Vec::new();
    let listening = fs::read_to_string("/proc/net/unix").unwrap_or_default();
    let listening = listening_sockets(&listening);
    for entry in fs::read_dir("/proc").into_iter().flatten().flatten() {
        let Some(pid) = entry.file_name().to_str().and_then(|n| n.parse().ok()) else {
            continue;
        };
        let name = fs::read_to_string(entry.path().join("comm")).unwrap_or_default();
        if name.trim_end() == SERVER
            // the servers of other users do not show their sockets, nor would they let us in
            && let Some(sockets) = sockets_of(&entry.path(), &listening)
        {
            found.push(Instance {
                pid: Some(pid),
                socket: sockets.into_iter().next(),
            });
        }
    }
    // the ones whose process does not show, if they do answer: a server that was killed leaves
    // its socket behind
    for entry in fs::read_dir(DEFAULT_PLACE.0)
        .into_iter()
        .flatten()
        .flatten()
    {
        let path = entry.path();
        let named = entry
            .file_name()
            .to_str()
            .is_some_and(|name| name.starts_with(DEFAULT_PLACE.1) && name.ends_with(".sock"));
        if named
            && !found.iter().any(|i| i.socket.as_ref() == Some(&path))
            && UnixStream::connect(&path).is_ok()
        {
            found.push(Instance {
                pid: None,
                socket: Some(path),
            });
        }
    }
    found.sort_by_key(|instance| instance.pid);
    found
}

/// The inode and the path of the sockets that listen, in the text of `/proc/net/unix`.
fn listening_sockets(text: &str) -> Vec<(u64, PathBuf)> {
    const LISTENS: u32 = 0x10000; // __SO_ACCEPTCON
    text.lines()
        .skip(1)
        .filter_map(|line| {
            // Num RefCount Protocol Flags Type St Inode Path: the path may hold spaces
            let mut rest = line;
            let mut fields = [""; 7];
            for field in &mut fields {
                let (word, after) = rest.trim_start().split_once(' ')?;
                (*field, rest) = (word, after);
            }
            let flags = u32::from_str_radix(fields[3], 16).ok()?;
            let named = !rest.is_empty() && !rest.starts_with('@');
            (flags & LISTENS != 0 && named).then_some((fields[6].parse().ok()?, rest.into()))
        })
        .collect()
}

/// The sockets among `listening` that the process at `process` (`/proc/<pid>`) has open; none if
/// it does not let us look.
fn sockets_of(process: &Path, listening: &[(u64, PathBuf)]) -> Option<Vec<PathBuf>> {
    let files = fs::read_dir(process.join("fd")).ok()?;
    let cwd = fs::read_link(process.join("cwd")).unwrap_or_default();
    let inodes: Vec<u64> = files
        .flatten()
        .filter_map(|file| {
            let link = fs::read_link(file.path()).ok()?;
            let inode = link.to_str()?.strip_prefix("socket:[")?.strip_suffix(']')?;
            inode.parse().ok()
        })
        .collect();
    let sockets = listening
        .iter()
        .filter(|(inode, _)| inodes.contains(inode))
        .map(|(_, path)| cwd.join(path)); // an absolute path stays as it is
    Some(sockets.collect())
}

/// Ask the server of the process `pid` to end, as Ctrl-C in its terminal does. Refused unless `pid`
/// is one of `instances`: nothing else is ever stopped.
pub fn stop(pid: u32, instances: &[Instance]) -> Result<(), String> {
    if !instances.iter().any(|instance| instance.pid == Some(pid)) {
        return Err(format!("no {SERVER} with pid {pid} runs on this machine"));
    }
    let output = Command::new("kill")
        .args(["-TERM", &pid.to_string()])
        .output()
        .map_err(|error| format!("cannot run kill: {error}"))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
    }
}

/// The endpoint of the server to connect to, among `instances`, or why there is none. When there
/// are several, `current` is kept while it runs.
pub fn choose(instances: &[Instance], current: Option<&Endpoint>) -> Result<Endpoint, String> {
    let open: Vec<(&Instance, Endpoint)> = instances
        .iter()
        .filter_map(|i| Some((i, Endpoint::Unix(i.socket.clone()?))))
        .collect();
    if let Some((_, endpoint)) = open.iter().find(|(_, e)| Some(e) == current) {
        return Ok(endpoint.clone());
    }
    match open.as_slice() {
        [(_, endpoint)] => Ok(endpoint.clone()),
        [] => Err(match instances.iter().find_map(|i| i.pid) {
            None => format!("no {SERVER} runs on this machine"),
            Some(pid) => format!(
                "{SERVER} runs (pid {pid}), but its control service is off: start it with \
                 -o capio.control.enabled=true"
            ),
        }),
        several => {
            let mut text = format!("{} servers run here: choose one, with", several.len());
            for (instance, endpoint) in several {
                let pid = instance
                    .pid
                    .map(|pid| format!("  (pid {pid})"))
                    .unwrap_or_default();
                text.push_str(&format!("\n  capio-monitor -e {endpoint}{pid}"));
            }
            Err(text)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;

    fn instance(pid: u32, socket: Option<&str>) -> Instance {
        Instance {
            pid: Some(pid),
            socket: socket.map(PathBuf::from),
        }
    }

    #[test]
    fn only_the_named_sockets_that_listen_count() {
        let text = "Num       RefCount Protocol Flags    Type St Inode Path\n\
            0000000000000000: 00000002 00000000 00010000 0001 01   451 /tmp/a b.sock\n\
            0000000000000000: 00000003 00000000 00000000 0001 03 117305 /tmp/connected\n\
            0000000000000000: 00000002 00000000 00010000 0001 01 99 @abstract\n\
            0000000000000000: 00000002 00000000 00010000 0001 01 98\n";
        assert_eq!(listening_sockets(text), vec![(451, "/tmp/a b.sock".into())]);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_sockets_of_a_process_are_found_wherever_they_are() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("any name.sock");
        let _listener = UnixListener::bind(&path).unwrap();
        let listening = listening_sockets(&fs::read_to_string("/proc/net/unix").unwrap());
        let sockets = sockets_of(Path::new("/proc/self"), &listening).unwrap();
        assert!(sockets.contains(&path), "{sockets:?}");
    }

    #[test]
    fn only_a_server_is_stopped() {
        let mut other = Command::new("sleep").arg("60").spawn().unwrap();
        let refused = stop(other.id(), &[instance(1, None)]).unwrap_err();
        assert!(refused.contains("no capio_server"), "{refused}");
        assert_eq!(other.try_wait().unwrap(), None);
        stop(other.id(), &[instance(other.id(), None)]).unwrap();
        assert!(!other.wait().unwrap().success());
    }

    #[test]
    fn the_one_server_is_chosen_and_the_reason_is_told_otherwise() {
        let on = instance(1, Some("/a"));
        let a = Endpoint::Unix("/a".into());
        assert_eq!(
            choose(&[on.clone(), instance(2, None)], None),
            Ok(a.clone())
        );
        assert!(choose(&[], None).unwrap_err().contains("no capio_server"));
        let off = choose(&[instance(7, None)], None).unwrap_err();
        assert!(off.contains("pid 7") && off.contains("capio.control.enabled=true"));
        let two = [on, instance(2, Some("/b"))];
        let several = choose(&two, None).unwrap_err();
        assert!(several.contains("-e unix:/a") && several.contains("-e unix:/b"));
        assert_eq!(choose(&two, Some(&a)), Ok(a)); // it stays with the one it watches
    }
}
