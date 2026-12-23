//! The files of every server, a page at a time. A run holds tens of thousands, so the backend
//! searches, sorts and groups them, and the page of the browser gets only the rows it shows.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde::Deserialize;
use serde_json::{Value, json};

use crate::format;
use crate::model::OpenDescriptor;
use crate::state::{Growth, State};

/// The most rows of a page.
const MOST_ROWS: usize = 1000;

/// Which files, in what order, and which page of them.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Query {
    /// Words that a file has in its path, its servers or its state.
    pub text: String,
    /// Only the files of this server.
    pub node: String,
    /// Only the files directly in this directory.
    pub within: Option<String>,
    pub uncommitted: bool,
    /// One row for each directory, with the totals of its files.
    pub grouped: bool,
    pub sort: String,
    pub down: bool,
    /// From 1.
    pub page: usize,
    pub size: usize,
}

struct File<'a> {
    node: &'a str,
    path: &'a str,
    memory: bool,
    directory: bool,
    committed: bool,
    size: i64,
    stored: i64,
    home: &'a str,
    open: &'a [OpenDescriptor],
}

impl File<'_> {
    fn growth<'s>(&self, state: &'s State) -> Option<&'s Growth> {
        let key = (self.node.to_string(), self.memory, self.path.to_string());
        state.files.get(&key)
    }

    fn state(&self) -> &'static str {
        match (self.directory, self.committed) {
            (true, _) => "directory",
            (_, true) => "committed",
            _ => "uncommitted",
        }
    }

    /// Whether it has every one of `words`, which are in lower case.
    fn has(&self, words: &[String]) -> bool {
        if words.is_empty() {
            return true;
        }
        let held = if self.memory { "memory" } else { "disk" };
        let text = [self.path, self.node, self.home, self.state(), held].join(" ");
        let text = text.to_lowercase();
        words.iter().all(|word| text.contains(word))
    }

    /// The threads that have it open.
    fn openers(&self) -> usize {
        let tids: BTreeSet<i64> = self.open.iter().map(|open| open.tid).collect();
        tids.len()
    }

    fn json(&self, state: &State, waits: &HashMap<&str, usize>) -> Value {
        let growth = self.growth(state);
        json!({
            "node": self.node, "path": self.path, "memory": self.memory,
            "directory": self.directory, "committed": self.committed,
            "size": self.size, "stored": self.stored, "home": self.home, "open": self.open,
            "writing": growth.map(|g| json!({"per_second": g.per_second, "changed_ms": g.changed_ms})),
            "waits": waits.get(self.path).unwrap_or(&0),
        })
    }
}

fn all(state: &State) -> impl Iterator<Item = File<'_>> {
    state.snapshot.servers.iter().flat_map(|server| {
        let node = server.node.as_str();
        let memory = server.files.memory.iter().map(move |file| File {
            node,
            path: &file.path,
            memory: true,
            directory: file.directory,
            committed: file.committed,
            size: file.size,
            stored: file.stored,
            home: &file.home,
            open: &file.open,
        });
        let disk = server.files.fs.iter().map(move |file| File {
            node,
            path: &file.path,
            memory: false,
            directory: file.directory,
            committed: file.committed,
            size: file.size,
            stored: 0,
            home: node,
            open: &[],
        });
        memory.chain(disk)
    })
}

/// How many apps wait for each path.
fn waits(state: &State) -> HashMap<&str, usize> {
    let mut waits = HashMap::new();
    for path in state.waiters().filter_map(|(_, waiter)| waiter.path()) {
        *waits.entry(path).or_default() += 1;
    }
    waits
}

/// The directory that holds `path`.
fn parent(path: &str) -> &str {
    match path.trim_end_matches('/').rfind('/') {
        None | Some(0) => "/",
        Some(at) => &path[..at],
    }
}

/// What the page needs to know of the files without reading them: whether they changed.
pub fn summary(state: &State) -> Value {
    let servers = state.snapshot.servers.iter().filter(|s| s.info.is_some());
    let truncated = servers.clone().filter(|server| server.files.truncated);
    json!({
        "read": servers
            .filter_map(|server| server.lists_taken)
            .map(format::milliseconds)
            .collect::<Vec<_>>(),
        "truncated": truncated
            .map(|server| json!({"node": server.node,
                "listed": server.files.memory.len() + server.files.fs.len()}))
            .collect::<Vec<_>>(),
    })
}

/// The file `path` of `node`, in memory or on disk if it matters.
pub fn one(state: &State, node: &str, path: &str, memory: Option<bool>) -> Value {
    let found = all(state).find(|file| {
        file.node == node && file.path == path && memory.is_none_or(|m| m == file.memory)
    });
    found.map_or(Value::Null, |file| file.json(state, &waits(state)))
}

/// A page of the files, or of their directories.
pub fn page(state: &State, query: &Query) -> Value {
    let words: Vec<String> = query
        .text
        .split_whitespace()
        .map(str::to_lowercase)
        .collect();
    let waits = waits(state);
    let found = all(state).filter(|file| {
        (query.node.is_empty() || query.node == file.node)
            && (!query.uncommitted || (!file.committed && !file.directory))
            && query
                .within
                .as_deref()
                .is_none_or(|d| d == parent(file.path))
            && file.has(&words)
    });
    if query.grouped {
        let mut rows = directories(found, &waits);
        rows.sort_by(|a, b| ordered(query, a.compare(b, &query.sort), a.path.cmp(b.path)));
        return cut(query, &rows, Directory::json);
    }
    let mut rows: Vec<File> = found.filter(|file| !file.directory).collect();
    if query.sort == "growth" {
        // looked up once for each file, not at each comparison
        let speed = |file: &File| file.growth(state).map_or(-1.0, |g| g.per_second);
        let mut fast: Vec<(f64, File)> =
            rows.into_iter().map(|file| (speed(&file), file)).collect();
        fast.sort_by(|(a, x), (b, y)| ordered(query, a.total_cmp(b), x.path.cmp(y.path)));
        rows = fast.into_iter().map(|(_, file)| file).collect();
    } else {
        let count = |file: &File| waits.get(file.path).copied().unwrap_or(0);
        rows.sort_by(|a, b| {
            let order = match query.sort.as_str() {
                "node" => a.node.cmp(b.node),
                "state" => a.state().cmp(b.state()).reverse(),
                "size" => a.size.cmp(&b.size),
                "open" => a.openers().cmp(&b.openers()),
                "waits" => count(a).cmp(&count(b)),
                "held" => a.memory.cmp(&b.memory),
                _ => a.path.cmp(b.path),
            };
            ordered(query, order, a.path.cmp(b.path).then(a.node.cmp(b.node)))
        });
    }
    cut(query, &rows, |file| file.json(state, &waits))
}

/// `order` in the direction asked for; `then` decides between equals.
fn ordered(query: &Query, order: Ordering, then: Ordering) -> Ordering {
    let order = if query.down { order.reverse() } else { order };
    order.then(then)
}

/// The rows of the page asked for, or of the last one if there are fewer pages now.
fn cut<T>(query: &Query, rows: &[T], write: impl Fn(&T) -> Value) -> Value {
    let size = query.size.clamp(1, MOST_ROWS);
    let pages = rows.len().div_ceil(size).max(1);
    let page = query.page.clamp(1, pages);
    let shown = rows.iter().skip((page - 1) * size).take(size);
    json!({
        "rows": shown.map(write).collect::<Vec<_>>(),
        "total": rows.len(),
        "page": page,
    })
}

struct Directory<'a> {
    path: &'a str,
    nodes: BTreeSet<&'a str>,
    files: usize,
    uncommitted: usize,
    size: i64,
    waits: usize,
}

impl Directory<'_> {
    fn compare(&self, other: &Self, by: &str) -> Ordering {
        match by {
            "node" => self.nodes.len().cmp(&other.nodes.len()),
            "files" => self.files.cmp(&other.files),
            "uncommitted" => self.uncommitted.cmp(&other.uncommitted),
            "size" => self.size.cmp(&other.size),
            "waits" => self.waits.cmp(&other.waits),
            _ => self.path.cmp(other.path),
        }
    }

    fn json(&self) -> Value {
        json!({"path": self.path, "nodes": self.nodes, "files": self.files,
            "uncommitted": self.uncommitted, "size": self.size, "waits": self.waits})
    }
}

/// The directories of `files`, and those that are empty.
fn directories<'a>(
    files: impl Iterator<Item = File<'a>>,
    waits: &HashMap<&str, usize>,
) -> Vec<Directory<'a>> {
    let mut found: BTreeMap<&str, Directory> = BTreeMap::new();
    let mut counted: BTreeSet<&str> = BTreeSet::new();
    for file in files {
        let path = if file.directory {
            file.path
        } else {
            parent(file.path)
        };
        let directory = found.entry(path).or_insert_with(|| Directory {
            path,
            nodes: BTreeSet::new(),
            files: 0,
            uncommitted: 0,
            size: 0,
            waits: 0,
        });
        directory.nodes.insert(file.node);
        if !file.directory {
            directory.files += 1;
            directory.uncommitted += usize::from(!file.committed);
            directory.size += file.size;
            // an app waits for a path once, however many servers hold it
            if let Some(waiting) = waits.get(file.path).filter(|_| counted.insert(file.path)) {
                directory.waits += waiting;
            }
        }
    }
    found.into_values().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::causes::tests::{server, waiter, world};
    use crate::model::MemoryFile;
    use crate::state::tests::state_with;

    /// Two servers with 120 files each in /d, one of them larger, and one file at the top.
    fn many() -> State {
        let mut snapshot = world();
        snapshot.servers = vec![
            server("a", vec![], vec![waiter(1, 1, "x", "/d/007")], "/top"),
            server("b", vec![], vec![], "/d"),
        ];
        snapshot.servers[1].files.memory[0].directory = true;
        for server in &mut snapshot.servers {
            for i in 0..120 {
                server.files.memory.push(MemoryFile {
                    path: format!("/d/{i:03}"),
                    size: if i == 100 { 9 } else { 1 },
                    committed: i != 5,
                    home: server.node.clone(),
                    ..Default::default()
                });
            }
        }
        state_with(snapshot)
    }

    fn ask(state: &State, query: Value) -> Value {
        page(state, &serde_json::from_value(query).unwrap())
    }

    #[test]
    fn the_whole_list_is_searched_and_sorted_and_not_only_a_page() {
        let state = many();
        let first = ask(&state, json!({"page": 1, "size": 50}));
        assert_eq!(
            (&first["total"], &first["rows"][49]["path"]),
            (&json!(241), &json!("/d/024"))
        );
        let last = ask(&state, json!({"page": 5, "size": 50}));
        assert_eq!(last["rows"].as_array().unwrap().len(), 41);
        let large = ask(&state, json!({"sort": "size", "down": true, "size": 2}));
        assert_eq!(large["rows"][1]["path"], "/d/100");
        let found = ask(&state, json!({"text": "D/11 b", "size": 50}));
        assert_eq!(found["total"], 10);
        let waited = ask(&state, json!({"sort": "waits", "down": true, "size": 1}));
        assert_eq!(
            (&waited["rows"][0]["path"], &waited["rows"][0]["waits"]),
            (&json!("/d/007"), &json!(1))
        );
        assert_eq!(
            ask(&state, json!({"uncommitted": true, "node": "b", "size": 9}))["total"],
            1
        );
    }

    #[test]
    fn a_page_that_is_not_there_any_more_is_the_last_one() {
        let state = many();
        let page = ask(&state, json!({"page": 99, "size": 100}));
        assert_eq!(
            (&page["page"], page["rows"].as_array().unwrap().len()),
            (&json!(3), 41)
        );
        let none = ask(&state, json!({"text": "nothing", "page": 4, "size": 100}));
        assert_eq!((&none["page"], &none["total"]), (&json!(1), &json!(0)));
    }

    #[test]
    fn the_directories_have_the_totals_of_their_files() {
        let state = many();
        let groups = ask(&state, json!({"grouped": true, "size": 50}));
        assert_eq!(groups["total"], 2);
        assert_eq!(
            groups["rows"][1],
            json!({"path": "/d", "nodes": ["a", "b"], "files": 240, "uncommitted": 2,
                "size": 256, "waits": 1})
        );
        assert_eq!(ask(&state, json!({"within": "/", "size": 5}))["total"], 1);
        assert_eq!(
            ask(&state, json!({"within": "/d", "size": 5}))["total"],
            240
        );
    }

    #[test]
    fn one_file_is_found_by_its_server_and_path() {
        let state = many();
        assert_eq!(one(&state, "b", "/d/100", None)["size"], 9);
        assert!(one(&state, "b", "/d/100", Some(false)).is_null());
        assert!(one(&state, "b", "/top", None).is_null());
    }
}
