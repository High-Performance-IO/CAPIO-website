//! What each view says: the rows of the lists, and the details of what is selected. Nothing here
//! is drawn: `ui.rs` gives it a place on the screen.

use std::time::SystemTime;

use ratatui::style::Color;
use ratatui::text::{Line, Span};

use crate::app::{App, EventKind, List, Tab, row_key};
use crate::format;
use crate::model::{ClientEntry, OpenDescriptor, TailnetLink, Waiter, client_kind_label};
use crate::table::{Cell, Column, Row, Table};
use crate::theme::{
    ACCENT, BAD, BRIGHT, FAINT, GOOD, HOT, MUTED, TEXT, VIOLET, WARN, bold, fg, kind, latency, wait,
};

/// The rows of `list`, before the filter and the order.
pub fn table(app: &App, list: List) -> Table {
    match list {
        List::Servers => servers(app),
        List::Apps => apps(app),
        List::History => history(app),
        List::Files => files(app),
        List::Blocked => blocked(app),
        List::Events => events(app),
    }
}

fn span(text: impl Into<String>, color: Color) -> Span<'static> {
    Span::styled(text.into(), fg(color))
}

fn strong(text: impl Into<String>, color: Color) -> Span<'static> {
    Span::styled(text.into(), bold(color))
}

/// A path, with its last part brighter: that is what tells two of them apart.
pub fn path_line(path: &str) -> Line<'static> {
    let start = path.trim_end_matches('/').rfind('/').map_or(0, |at| at + 1);
    Line::from(vec![
        span(&path[..start], MUTED),
        span(&path[start..], BRIGHT),
    ])
}

fn node_cell(node: &str) -> Cell {
    Cell::text(span(node, TEXT))
}

fn number_cell(number: usize, color: Color) -> Cell {
    let color = if number == 0 { FAINT } else { color };
    Cell::number(span(number.to_string(), color), number as f64)
}

/// The app of a waiter, with its thread.
pub fn who(waiter: &Waiter) -> String {
    match (&waiter.app, waiter.client) {
        (Some(app), client) => format!("{app} ({client})"),
        (None, client) if client >= 0 => format!("thread {client}"),
        _ => "another server".into(),
    }
}

/// What the app sees when `waiter` is released.
pub fn release_effect(waiter: &Waiter) -> String {
    let effect = match waiter.request() {
        "open" => "its open fails: no such file (ENOENT)",
        "stat" => "its stat fails: no such file (ENOENT)",
        "read" => "its read ends as at the end of the file",
        "clone" => "the new thread goes on",
        _ => "the server answers as if there were nothing to wait for",
    };
    format!("{}: {effect}.", who(waiter))
}

/// What a waiter waits for, for people: "to be created" rather than "its creation".
pub fn reason(waiter: &Waiter) -> &str {
    match waiter.waits_for() {
        "its creation" => "to be created",
        "its commit" => "to be committed",
        "its data" => "for more data",
        "its entries" => "for its entries",
        "its consent" => "for its consent",
        "" => "",
        other => other,
    }
}

// ---- the servers

fn servers(app: &App) -> Table {
    let columns = vec![
        Column::new("server"),
        Column::new("state"),
        Column::new("apps").right(),
        Column::new("blocked").right(),
        Column::new("files").right(),
        Column::new("memory").right().optional(2),
        Column::new("uptime").right().optional(3),
        Column::new("reached").optional(4),
    ];
    let row = |node: &str, state: Span<'static>, cells: Vec<Cell>| Row {
        key: node.to_string(),
        cells: [Cell::text(strong(node, BRIGHT)), Cell::text(state)]
            .into_iter()
            .chain(cells)
            .collect(),
        search: node.to_string(),
    };
    let nothing = || vec![Cell::number("", -1.0); 6];
    let mut rows = Vec::new();
    for server in &app.snapshot.servers {
        let Some(info) = &server.info else {
            let state = if server.control_is_off() {
                span("● control off", WARN)
            } else {
                span("● no answer", BAD)
            };
            rows.push(row(&server.node, state, nothing()));
            continue;
        };
        let blocked = app.waiters().filter(|(on, _)| *on == server.node).count();
        let stored: i64 = server.files.memory.iter().map(|file| file.stored).sum();
        let state = if server.error.is_some() {
            span("● partial", WARN)
        } else {
            span("● up", GOOD)
        };
        let cells = vec![
            number_cell(server.clients.len(), TEXT),
            number_cell(blocked, WARN),
            number_cell(server.files.memory.len() + server.files.fs.len(), TEXT),
            Cell::number(span(format::bytes(stored as f64), TEXT), stored as f64),
            Cell::number(span(format::duration(info.uptime_s), MUTED), info.uptime_s),
            Cell::text(span(
                if server.direct { "directly" } else { "relayed" },
                MUTED,
            )),
        ];
        rows.push(row(&server.node, state, cells));
    }
    for (node, since) in &app.lost {
        let ago = since.elapsed().unwrap_or_default().as_secs_f64();
        let state = span(format!("○ gone {}", format::duration(ago)), BAD);
        rows.push(row(node, state, nothing()));
    }
    // the machines of the tailnet where no server answers
    for node in &app.snapshot.headscale {
        let known = rows.iter().any(|r| r.key.eq_ignore_ascii_case(&node.name));
        if !known {
            let state = if node.online {
                span("○ no server", MUTED)
            } else {
                span("○ offline", FAINT)
            };
            rows.push(row(&node.name, state, nothing()));
        }
    }
    Table::new(columns, rows)
}

// ---- the apps

fn waits(app: &App, node: &str, tid: i64) -> Option<Waiter> {
    app.waiters()
        .find(|(on, waiter)| *on == node && waiter.client == tid)
        .map(|(_, waiter)| waiter.clone())
}

fn apps(app: &App) -> Table {
    let columns = vec![
        Column::new("server"),
        Column::new("app"),
        Column::new("through"),
        Column::new("state"),
        Column::new("in").optional(4),
        Column::new("file").path(),
        Column::new("writes").right().optional(1),
        Column::new("pid").right().optional(3),
        Column::new("tid").right().optional(2),
    ];
    let mut rows = Vec::new();
    for server in app
        .snapshot
        .servers
        .iter()
        .filter(|s| app.in_scope(&s.node))
    {
        for client in &server.clients {
            let through = client_kind_label(&client.kind, &client.variant);
            let waiter = waits(app, &server.node, client.tid);
            let (state, doing, path) = match &waiter {
                Some(waiter) => {
                    let since = format!("◷ blocked {}", format::duration(waiter.seconds));
                    let color = if waiter.seconds < 60.0 { WARN } else { BAD };
                    (
                        // the longest wait comes first
                        Cell::number(span(since, color), -waiter.seconds),
                        span(waiter.request(), color),
                        waiter.path().unwrap_or_default(),
                    )
                }
                None => {
                    let path = client.produced.last().map_or("", String::as_str);
                    let doing = if path.is_empty() { "" } else { "write" };
                    let state = Cell::number(span("● running", GOOD), 1.0);
                    (state, span(doing, MUTED), path)
                }
            };
            let path = path_line(path);
            rows.push(Row {
                key: row_key(&server.node, client.tid),
                search: format!(
                    "{} {} {through} {} {} {}",
                    server.node,
                    client.app,
                    client.pid,
                    client.tid,
                    waiter.map_or("running".into(), |w| format!("blocked {}", w.name))
                ),
                cells: vec![
                    node_cell(&server.node),
                    Cell::text(strong(&client.app, BRIGHT)),
                    Cell::text(span(through, kind(&client.kind))),
                    state,
                    Cell::text(doing),
                    Cell::text(path),
                    number_cell(client.produced.len(), TEXT),
                    Cell::number(span(client.pid.to_string(), MUTED), client.pid as f64),
                    Cell::number(span(client.tid.to_string(), MUTED), client.tid as f64),
                ],
            });
        }
    }
    Table::new(columns, rows)
}

fn history(app: &App) -> Table {
    let columns = vec![
        Column::new("server"),
        Column::new("app"),
        Column::new("through"),
        Column::new("state"),
        Column::new("connected"),
        Column::new("left"),
        Column::new("stayed").right(),
        Column::new("pid").right().optional(2),
        Column::new("tid").right().optional(1),
    ];
    let mut rows = Vec::new();
    for server in app
        .snapshot
        .servers
        .iter()
        .filter(|s| app.in_scope(&s.node))
    {
        for entry in &server.history {
            let through = client_kind_label(&entry.kind, &entry.variant);
            let left = entry.disconnected_ms;
            let stayed = (left.unwrap_or_else(format::now_ms) - entry.connected_ms) as f64 / 1e3;
            let state = match left {
                Some(_) => span("○ left", MUTED),
                None => span("● connected", GOOD),
            };
            rows.push(Row {
                key: row_key(
                    &server.node,
                    format!("{}@{}", entry.tid, entry.connected_ms),
                ),
                search: format!(
                    "{} {} {through} {} {} {}",
                    server.node, entry.app, entry.pid, entry.tid, state.content
                ),
                cells: vec![
                    node_cell(&server.node),
                    Cell::text(strong(&entry.app, BRIGHT)),
                    Cell::text(span(through, kind(&entry.kind))),
                    Cell::text(state),
                    Cell::number(
                        span(format::clock_ms(entry.connected_ms), TEXT),
                        entry.connected_ms as f64,
                    ),
                    Cell::number(
                        span(left.map(format::clock_ms).unwrap_or_default(), TEXT),
                        left.unwrap_or(i64::MAX) as f64,
                    ),
                    Cell::number(span(format::duration(stayed), TEXT), stayed),
                    Cell::number(span(entry.pid.to_string(), MUTED), entry.pid as f64),
                    Cell::number(span(entry.tid.to_string(), MUTED), entry.tid as f64),
                ],
            });
        }
    }
    Table::new(columns, rows)
}

// ---- the files

/// A file of a server, in memory or on its file system.
#[derive(Clone, Debug)]
pub struct FileView {
    pub node: String,
    pub path: String,
    pub memory: bool,
    pub directory: bool,
    pub committed: bool,
    pub size: i64,
    pub stored: i64,
    pub home: String,
    pub open: Vec<OpenDescriptor>,
}

impl FileView {
    fn key(&self) -> String {
        let place = if self.memory { "mem" } else { "fs" };
        row_key(&self.node, format!("{place}{}", self.path))
    }
}

fn all_files(app: &App) -> impl Iterator<Item = FileView> {
    app.snapshot.servers.iter().flat_map(|server| {
        let memory = server.files.memory.iter().map(|file| FileView {
            node: server.node.clone(),
            path: file.path.clone(),
            memory: true,
            directory: file.directory,
            committed: file.committed,
            size: file.size,
            stored: file.stored,
            home: file.home.clone(),
            open: file.open.clone(),
        });
        let fs = server.files.fs.iter().map(|file| FileView {
            node: server.node.clone(),
            path: file.path.clone(),
            memory: false,
            directory: file.directory,
            committed: file.committed,
            size: file.size,
            stored: 0,
            home: server.node.clone(),
            open: Vec::new(),
        });
        memory.chain(fs)
    })
}

/// The file of the row `key` of the Files view.
pub fn file(app: &App, key: &str) -> Option<FileView> {
    all_files(app).find(|file| file.key() == key)
}

/// The files at `path`, on every server that holds it.
pub fn holders(app: &App, path: &str) -> Vec<FileView> {
    all_files(app).filter(|file| file.path == path).collect()
}

fn files(app: &App) -> Table {
    let columns = vec![
        Column::new("path").path(),
        Column::new("server"),
        Column::new("state"),
        Column::new("size").right(),
        Column::new("open by").right().optional(1),
        Column::new("held").optional(2),
        Column::new("home").optional(3),
    ];
    let rows = all_files(app)
        .filter(|file| app.in_scope(&file.node))
        .map(|file| {
            let state = if file.committed {
                span("● committed", GOOD)
            } else if file.directory {
                span("▸ directory", MUTED)
            } else {
                span("◌ being written", WARN)
            };
            let size = if file.directory {
                Cell::number("", -1.0)
            } else {
                Cell::number(
                    span(format::bytes(file.size as f64), TEXT),
                    file.size as f64,
                )
            };
            let held = if file.memory { "in memory" } else { "on disk" };
            Row {
                key: file.key(),
                search: format!(
                    "{} {} {} {held} {}",
                    file.path, file.node, state.content, file.home
                ),
                cells: vec![
                    Cell::text(path_line(&file.path)),
                    node_cell(&file.node),
                    Cell::text(state),
                    size,
                    number_cell(file.open.len(), TEXT),
                    Cell::text(span(held, MUTED)),
                    Cell::text(span(&file.home, MUTED)),
                ],
            }
        })
        .collect();
    Table::new(columns, rows)
}

// ---- the blocked apps

fn blocked(app: &App) -> Table {
    let columns = vec![
        Column::new("waiting").right(),
        Column::new("app"),
        Column::new("in"),
        Column::new("file").path(),
        Column::new("waits").optional(1),
        Column::new("server"),
        Column::new("can").optional(2),
        Column::new("id").right().optional(3),
    ];
    let rows = app
        .waiters()
        .filter(|(node, _)| app.in_scope(node))
        .map(|(node, waiter)| Row {
            key: row_key(node, waiter.id),
            search: format!("{node} {} {}", who(waiter), waiter.name),
            cells: vec![
                Cell::number(
                    strong(format::duration(waiter.seconds), wait(waiter.seconds)),
                    waiter.seconds,
                ),
                Cell::text(strong(who(waiter), BRIGHT)),
                Cell::text(span(waiter.request(), ACCENT)),
                Cell::text(path_line(waiter.path().unwrap_or(&waiter.name))),
                Cell::text(span(reason(waiter), TEXT)),
                node_cell(node),
                Cell::text(if waiter.releasable {
                    span("release", GOOD)
                } else {
                    span("commit only", MUTED)
                }),
                Cell::number(span(waiter.id.to_string(), FAINT), waiter.id as f64),
            ],
        })
        .collect();
    Table::new(columns, rows)
}

// ---- the events

/// The mark, the word and the colour of a kind of event.
pub fn event_look(kind: EventKind) -> (&'static str, &'static str, Color) {
    match kind {
        EventKind::ServerUp => ("▲", "server up", GOOD),
        EventKind::ServerDown => ("▼", "server down", BAD),
        EventKind::Joined => ("+", "connected", GOOD),
        EventKind::Left => ("-", "left", MUTED),
        EventKind::Blocked => ("◷", "blocked", WARN),
        EventKind::Unblocked => ("▸", "unblocked", ACCENT),
        EventKind::Committed => ("✓", "committed", VIOLET),
        EventKind::Action => ("»", "you", BRIGHT),
        EventKind::Problem => ("!", "problem", BAD),
    }
}

fn events(app: &App) -> Table {
    let columns = vec![
        Column::new("time"),
        Column::new("event"),
        Column::new("server"),
        Column::new("what"),
    ];
    let mut columns = columns;
    columns[3].flexible = true;
    let rows = app
        .events
        .iter()
        .filter(|event| event.node.is_empty() || app.in_scope(&event.node))
        .map(|event| {
            let (mark, word, color) = event_look(event.kind);
            Row {
                key: event.number.to_string(),
                search: format!("{word} {} {}", event.node, event.text),
                cells: vec![
                    Cell::number(span(format::clock(event.when), MUTED), event.number as f64),
                    Cell::text(span(format!("{mark} {word}"), color)),
                    node_cell(&event.node),
                    Cell::text(span(&event.text, TEXT)),
                ],
            }
        })
        .collect();
    Table::new(columns, rows)
}

// ---- the details of what is selected

fn heading(text: &str) -> Line<'static> {
    Line::from(strong(text, ACCENT))
}

fn field(name: &str, value: impl Into<Span<'static>>) -> Line<'static> {
    Line::from(vec![span(format!("{name:<11}"), MUTED), value.into()])
}

fn field_line(name: &str, mut value: Line<'static>) -> Line<'static> {
    value.spans.insert(0, span(format!("{name:<11}"), MUTED));
    value
}

/// The title and the lines about what is selected in the current view.
pub fn detail(app: &App) -> Option<(String, Vec<Line<'static>>)> {
    if app.tab == Tab::Links {
        return link_detail(app);
    }
    let key = app.selected()?;
    match app.list()? {
        List::Servers => Some((key.to_string(), server_detail(app, key))),
        List::Apps => app_detail(app, key),
        List::History => history_detail(app, key),
        List::Files => file_detail(app, key),
        List::Blocked => blocked_detail(app, key),
        List::Events => {
            let event = app.events.iter().find(|e| e.number.to_string() == key)?;
            let (mark, word, color) = event_look(event.kind);
            let mut lines = vec![
                field("event", span(format!("{mark} {word}"), color)),
                field("time", span(format::clock(event.when), TEXT)),
            ];
            if !event.node.is_empty() {
                lines.push(field("server", span(&event.node, TEXT)));
            }
            lines.push(Line::default());
            lines.push(Line::from(span(&event.text, BRIGHT)));
            Some(("Event".into(), lines))
        }
    }
}

fn server_detail(app: &App, node: &str) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    let Some(server) = app.snapshot.server(node) else {
        if let Some(since) = app.lost.get(node) {
            lines.push(field("gone since", span(format::clock(*since), BAD)));
            lines.push(Line::from(span(
                "No server lists it any more: it ended, or the network to it is down.",
                MUTED,
            )));
        }
        if let Some(machine) = app.snapshot.headscale.iter().find(|n| n.name == node) {
            let online = if machine.online {
                span("online", GOOD)
            } else {
                span("offline", BAD)
            };
            lines.push(field("tailnet", online));
            lines.push(field("addresses", span(machine.addresses.join(" "), TEXT)));
            if !machine.online {
                lines.push(field("last seen", span(&machine.last_seen, TEXT)));
            }
        }
        return lines;
    };
    if server.control_is_off() {
        lines.extend([
            Line::from(span(
                "It runs, but its control service is off, so it tells nothing more.",
                WARN,
            )),
            Line::from(span("Start it again, on its machine, with:", TEXT)),
            Line::from(span("  -o capio.control.enabled=true", ACCENT)),
        ]);
        return lines;
    }
    if let Some(error) = &server.error {
        lines.push(Line::from(span(error, BAD)));
        lines.push(Line::default());
    }
    if let Some(info) = &server.info {
        lines.push(field(
            "backend",
            span(
                format!("{}, found by {}", info.backend, info.discovery),
                TEXT,
            ),
        ));
        if !info.root.is_empty() {
            lines.push(field_line("disk root", path_line(&info.root)));
        }
        lines.push(field(
            "process",
            span(
                format!(
                    "pid {}, {}, CAPIO {}",
                    info.pid,
                    format::count(info.threads as usize, "thread"),
                    info.version
                ),
                TEXT,
            ),
        ));
    }
    lines.push(field_line(
        "reached",
        Line::from(if server.direct {
            span(format!("directly, {}", server.via), TEXT)
        } else {
            span(format!("relayed by {}", relay_name(app, &server.via)), TEXT)
        }),
    ));
    let links: Vec<Line<'static>> = app
        .live_nodes()
        .iter()
        .filter(|to| *to != node)
        .map(|to| {
            let mut spans = vec![span("  → ", FAINT), span(format!("{to:<14} "), TEXT)];
            spans.extend(link_summary(app, node, to));
            Line::from(spans)
        })
        .collect();
    if !links.is_empty() {
        lines.push(Line::default());
        lines.push(heading("Links"));
        lines.extend(links);
    }
    if !server.clients.is_empty() {
        lines.push(Line::default());
        lines.push(heading("Apps"));
        lines.extend(
            server
                .clients
                .iter()
                .map(|client| server_app(app, node, client)),
        );
    }
    lines
}

/// An app in the details of its server.
fn server_app(app: &App, node: &str, client: &ClientEntry) -> Line<'static> {
    let through = client_kind_label(&client.kind, &client.variant);
    let waiter = waits(app, node, client.tid);
    let mark = match &waiter {
        Some(waiter) => span("  ◷ ", wait(waiter.seconds.max(10.0))),
        None => span("  ● ", GOOD),
    };
    let mut spans = vec![
        mark,
        span(format!("{:<14} ", client.app), TEXT),
        span(format!("{through:<11}"), kind(&client.kind)),
    ];
    if let Some(waiter) = waiter {
        let since = format::duration(waiter.seconds);
        let path = waiter.path().unwrap_or_default();
        let name = path.rsplit('/').next().unwrap_or_default();
        spans.push(span(
            format!("blocked {since} in {} of {name}", waiter.request()),
            wait(waiter.seconds.max(10.0)),
        ));
    }
    Line::from(spans)
}

/// The server that relays for the ones reached through the endpoint `via`.
fn relay_name(app: &App, via: &str) -> String {
    app.snapshot
        .servers
        .iter()
        .find(|server| server.direct && server.via == via)
        .map_or(via.to_string(), |server| server.node.clone())
}

/// The path of the tailnet from `from` to `to`, if the backend is a tailnet.
pub fn tailnet_link(app: &App, from: &str, to: &str) -> Option<TailnetLink> {
    app.snapshot
        .server(from)?
        .peers
        .as_ref()?
        .tailnet_links()
        .into_iter()
        .find(|link| link.peer.eq_ignore_ascii_case(to))
}

fn tailnet_span(link: &TailnetLink) -> Span<'static> {
    if !link.online {
        span("offline", BAD)
    } else if !link.direct.is_empty() {
        span("direct", GOOD)
    } else if !link.relay.is_empty() {
        span(format!("relay {}", link.relay), HOT)
    } else {
        span("no path yet", MUTED)
    }
}

/// The latency, the bandwidth and the path of a link, in one line.
fn link_summary(app: &App, from: &str, to: &str) -> Vec<Span<'static>> {
    let mut spans = Vec::new();
    match app.links.get(&(from.to_string(), to.to_string())) {
        None => spans.push(span("not measured", FAINT)),
        Some(record) => {
            if let Some(ping) = &record.link.ping {
                let us = ping.rtt_us_median;
                spans.push(span(format!("{:>7}", format::latency(us)), latency(us)));
            }
            if let Some(probe) = &record.link.probe {
                spans.push(span(format!("  {:>11}", format::rate(probe.mbit_s)), TEXT));
            }
            if record.link.error.is_some() {
                spans.push(span("failed", BAD));
            }
        }
    }
    if let Some(link) = tailnet_link(app, from, to) {
        spans.push(Span::raw("  "));
        spans.push(tailnet_span(&link));
    }
    spans
}

fn find_client<'a>(app: &'a App, key: &str) -> Option<(&'a str, &'a ClientEntry)> {
    app.snapshot.servers.iter().find_map(|server| {
        server
            .clients
            .iter()
            .find(|client| row_key(&server.node, client.tid) == key)
            .map(|client| (server.node.as_str(), client))
    })
}

fn app_detail(app: &App, key: &str) -> Option<(String, Vec<Line<'static>>)> {
    let (node, client) = find_client(app, key)?;
    let through = client_kind_label(&client.kind, &client.variant);
    let mut lines = vec![
        field("server", span(node, TEXT)),
        field("through", span(through, kind(&client.kind))),
        field(
            "process",
            span(format!("pid {}, thread {}", client.pid, client.tid), TEXT),
        ),
    ];
    let connected = app.snapshot.server(node).and_then(|server| {
        server
            .history
            .iter()
            .rev()
            .find(|e| e.tid == client.tid && e.disconnected_ms.is_none())
    });
    if let Some(entry) = connected {
        let ago = (format::now_ms() - entry.connected_ms) as f64 / 1e3;
        let since = format!(
            "{} ({} ago)",
            format::clock_ms(entry.connected_ms),
            format::duration(ago)
        );
        lines.push(field("connected", span(since, TEXT)));
    }
    if let Some(waiter) = waits(app, node, client.tid) {
        lines.push(Line::default());
        lines.extend(why(app, node, &waiter));
    }
    lines.push(Line::default());
    lines.push(heading(&match client.produced.len() {
        0 => "Writes no file".to_string(),
        files => format!("Writes {}", format::count(files, "file")),
    }));
    for path in &client.produced {
        lines.push(path_line(path));
    }
    Some((client.app.clone(), lines))
}

fn history_detail(app: &App, key: &str) -> Option<(String, Vec<Line<'static>>)> {
    let row = app.table.rows.iter().find(|row| row.key == key)?;
    let lines = app
        .table
        .columns
        .iter()
        .zip(&row.cells)
        .map(|(column, cell)| field_line(column.title, cell.line.clone()))
        .collect();
    Some(("Connection".into(), lines))
}

fn file_detail(app: &App, key: &str) -> Option<(String, Vec<Line<'static>>)> {
    let file = file(app, key)?;
    let place = if file.memory { "in memory" } else { "on disk" };
    let mut lines = vec![
        path_line(&file.path),
        Line::default(),
        field("held by", span(format!("{}, {place}", file.node), TEXT)),
        field(
            "state",
            if file.committed {
                span("committed: readers know it is complete", GOOD)
            } else {
                span("not committed: readers may wait for more", WARN)
            },
        ),
    ];
    if !file.directory {
        lines.push(field("size", span(format::bytes(file.size as f64), TEXT)));
        if file.memory && file.stored != file.size {
            let stored = format!("{} on this server", format::bytes(file.stored as f64));
            lines.push(field("stored", span(stored, TEXT)));
        }
    }
    if !file.home.is_empty() && file.home != file.node {
        lines.push(field("home", span(&file.home, TEXT)));
    }
    if !file.open.is_empty() {
        lines.push(Line::default());
        lines.push(heading("Open in"));
        for open in &file.open {
            let name = find_client(app, &row_key(&file.node, open.tid))
                .map_or("an app that left".to_string(), |(_, client)| {
                    client.app.clone()
                });
            lines.push(Line::from(vec![
                strong(name, BRIGHT),
                span(
                    format!("  thread {}, descriptor {}", open.tid, open.fd),
                    MUTED,
                ),
            ]));
        }
    }
    let waiting: Vec<Line<'static>> = app
        .waiters()
        .filter(|(_, waiter)| waiter.path() == Some(file.path.as_str()))
        .map(|(node, waiter)| {
            Line::from(vec![
                strong(who(waiter), BRIGHT),
                span(
                    format!(
                        "  on {node}, in {} for {}",
                        waiter.request(),
                        format::duration(waiter.seconds)
                    ),
                    MUTED,
                ),
            ])
        })
        .collect();
    if !waiting.is_empty() {
        lines.push(Line::default());
        lines.push(heading("Waiting for it"));
        lines.extend(waiting);
    }
    Some(("File".into(), lines))
}

fn blocked_detail(app: &App, key: &str) -> Option<(String, Vec<Line<'static>>)> {
    let (node, waiter) = app.waiter(key)?;
    let mut lines = why(app, node, waiter);
    lines.push(Line::default());
    lines.push(heading("What you can do"));
    if waiter.releasable {
        lines.push(Line::from(vec![
            strong("r ", ACCENT),
            span("release  ", BRIGHT),
            span(release_effect(waiter), TEXT),
        ]));
    }
    if waiter
        .path()
        .is_some_and(|path| holders(app, path).iter().any(|f| !f.committed))
    {
        lines.push(Line::from(vec![
            strong("c ", ACCENT),
            span("commit   ", BRIGHT),
            span(
                "Its file counts as complete, for every app that waits for it.",
                TEXT,
            ),
        ]));
    }
    Some((who(waiter), lines))
}

/// Why `waiter` waits: what for, who holds the file, who writes it, and what holds that app up.
fn why(app: &App, node: &str, waiter: &Waiter) -> Vec<Line<'static>> {
    let mut lines = vec![heading("Blocked")];
    let Some(path) = waiter.path() else {
        lines.push(Line::from(span(&waiter.name, TEXT)));
        return lines;
    };
    lines.push(Line::from(vec![
        span("for ", MUTED),
        strong(format::duration(waiter.seconds), wait(waiter.seconds)),
        span(format!(" on {node}, in "), MUTED),
        span(waiter.request(), ACCENT),
        span(", waiting for", MUTED),
    ]));
    lines.push(path_line(path));
    lines.push(Line::from(span(reason(waiter), TEXT)));
    lines.push(Line::default());
    lines.push(heading("Why"));

    let holders = holders(app, path);
    for file in &holders {
        lines.push(Line::from(vec![
            span(&file.node, BRIGHT),
            span(
                format!(" holds it: {}, ", format::bytes(file.size as f64)),
                TEXT,
            ),
            if file.committed {
                span("committed", GOOD)
            } else {
                span("not committed", WARN)
            },
        ]));
    }
    let chain = app.chain(node, waiter.client, path);
    if chain.producers.is_empty() {
        lines.push(Line::from(span(
            if holders.is_empty() {
                "No server holds it and no connected app writes it. The app that should create \
                 it did not start yet, ended, or uses another path."
            } else {
                "No connected app writes it any more: nothing will wake this wait by itself."
            },
            WARN,
        )));
    }
    for (index, producer) in chain.producers.iter().enumerate() {
        let mut spans = vec![
            span(if index == 0 { "" } else { "↳ " }, FAINT),
            strong(format!("{} ({})", producer.app, producer.tid), BRIGHT),
            span(format!(" on {} writes it", producer.node), TEXT),
        ];
        match &producer.waits_for {
            None => spans.push(span(", and is running", GOOD)),
            Some(_) => spans.push(span(", but waits itself for", WARN)),
        }
        lines.push(Line::from(spans));
        if let Some(path) = &producer.waits_for {
            lines.push(path_line(path));
        }
    }
    if chain.deadlock {
        lines.push(Line::from(strong(
            "Deadlock: these apps wait for each other. Release one of them.",
            BAD,
        )));
    }
    lines
}

/// The two servers of the selected link of the Links view.
pub fn selected_link(app: &App) -> Option<(String, String)> {
    let nodes = app.live_nodes();
    let (a, b) = app.link;
    (a != b).then_some((nodes.get(a)?.clone(), nodes.get(b)?.clone()))
}

/// The round trip of the link between `a` and `b`, in µs: the mean of the two directions.
pub fn round_trip(app: &App, a: &str, b: &str) -> Option<f64> {
    let trip = |from: &str, to: &str| {
        let record = app.links.get(&(from.to_string(), to.to_string()))?;
        Some(record.link.ping.as_ref()?.rtt_us_median)
    };
    match (trip(a, b), trip(b, a)) {
        (Some(one), Some(two)) => Some((one + two) / 2.0),
        (one, two) => one.or(two),
    }
}

/// What was measured from a server to another.
fn direction(app: &App, from: &str, to: &str) -> Vec<Line<'static>> {
    let mut lines = vec![heading(&format!("{from} → {to}"))];
    let Some(record) = app.links.get(&(from.to_string(), to.to_string())) else {
        lines.push(Line::from(span("not measured yet: press m", MUTED)));
        return lines;
    };
    if let Some(ping) = &record.link.ping {
        let us = ping.rtt_us_median;
        lines.push(field_line(
            "round trip",
            Line::from(vec![
                strong(format::latency(us), latency(us)),
                span(
                    format!(
                        "  {} … {}",
                        format::latency(ping.rtt_us_min),
                        format::latency(ping.rtt_us_max)
                    ),
                    MUTED,
                ),
            ]),
        ));
    }
    match (&record.link.probe, &record.link.error) {
        (Some(probe), _) => lines.push(field_line(
            "bandwidth",
            Line::from(vec![
                strong(format::rate(probe.mbit_s), BRIGHT),
                span(
                    format!("  with {}", format::bytes(probe.bytes as f64)),
                    MUTED,
                ),
            ]),
        )),
        (None, Some(error)) => lines.push(Line::from(span(error, BAD))),
        (None, None) => lines.push(field("bandwidth", span("not measured yet: press m", MUTED))),
    }
    lines
}

fn link_detail(app: &App) -> Option<(String, Vec<Line<'static>>)> {
    let (a, b) = selected_link(app)?;
    let mut lines = direction(app, &a, &b);
    lines.push(Line::default());
    lines.extend(direction(app, &b, &a));
    if let Some(link) = tailnet_link(app, &a, &b) {
        lines.push(Line::default());
        lines.push(heading("Tailnet"));
        lines.push(field("path", tailnet_span(&link)));
        if !link.direct.is_empty() {
            lines.push(field("address", span(&link.direct, TEXT)));
        }
        lines.push(field(
            "traffic",
            span(
                format!(
                    "{} in, {} out",
                    format::bytes(link.rx_bytes as f64),
                    format::bytes(link.tx_bytes as f64)
                ),
                TEXT,
            ),
        ));
    }
    Some(("Link".into(), lines))
}

/// How long ago the last refresh was.
pub fn age(app: &App) -> Option<f64> {
    let taken = app.snapshot.taken?;
    Some(
        SystemTime::now()
            .duration_since(taken)
            .unwrap_or_default()
            .as_secs_f64(),
    )
}
