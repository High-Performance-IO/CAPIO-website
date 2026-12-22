//! How the interface is drawn: one function for each view.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, Cell, Clear, Paragraph, Row, Table, TableState, Tabs, Wrap};

use crate::app::{App, Input, Tab};
use crate::model::client_kind_label;
use crate::monitor::Link;

/// Draw the whole interface.
pub fn draw(frame: &mut Frame, app: &App) {
    let [header, body, footer] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(3),
        Constraint::Length(2),
    ])
    .areas(frame.area());

    let titles: Vec<String> = Tab::ALL
        .iter()
        .enumerate()
        .map(|(i, tab)| format!("{} {}", i + 1, tab.title()))
        .collect();
    frame.render_widget(
        Tabs::new(titles)
            .select(Tab::ALL.iter().position(|t| *t == app.tab).unwrap_or(0))
            .highlight_style(Style::new().bold().reversed())
            .divider("│"),
        header,
    );

    match app.tab {
        Tab::Topology => topology(frame, app, body),
        Tab::Servers => servers(frame, app, body),
        Tab::Apps => apps(frame, app, body),
        Tab::Files => files(frame, app, body),
        Tab::Blocked => blocked(frame, app, body),
        Tab::Links => links(frame, app, body),
        Tab::Events => events(frame, app, body),
        Tab::Console => console(frame, app, body),
    }

    let input = match &app.input {
        Input::Filter => format!("filter: {}▏", app.filter),
        Input::Console => format!("> {}▏", app.console),
        _ if !app.filter.is_empty() => format!("filter: {} (Esc clears)", app.filter),
        _ => help(app.tab).to_string(),
    };
    frame.render_widget(
        Paragraph::new(vec![
            Line::from(app.status.clone()).fg(Color::Cyan),
            Line::from(input).dim(),
        ]),
        footer,
    );

    if let Input::Confirm(pending) = &app.input {
        let area = centered(frame.area(), 70, 5);
        frame.render_widget(Clear, area);
        frame.render_widget(
            Paragraph::new(pending.question.clone())
                .wrap(Wrap { trim: true })
                .block(Block::bordered().title(" confirm ").fg(Color::Yellow)),
            area,
        );
    }
}

fn help(tab: Tab) -> &'static str {
    match tab {
        Tab::Apps => "h history  / filter  ↑↓ select  Tab views  : console  R refresh  q quit",
        Tab::Files => "c commit  / filter  ↑↓ select  Tab views  : console  q quit",
        Tab::Blocked => "r release  c commit its file  / filter  ↑↓ select  : console  q quit",
        Tab::Links => "m measure latency and bandwidth  Tab views  q quit",
        Tab::Servers => "g config  ↑↓ select  Tab views  : console  R refresh  q quit",
        Tab::Console => ": type a request (help)  ↑↓ scroll  Tab views  q quit",
        _ => "Tab/1-8 views  m measure links  / filter  : console  R refresh  q quit",
    }
}

fn centered(area: Rect, width: u16, height: u16) -> Rect {
    let width = width.min(area.width);
    let height = height.min(area.height);
    Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - height) / 2,
        width,
        height,
    )
}

fn table<'a>(
    rows: Vec<Row<'a>>,
    header: &[&'a str],
    widths: Vec<Constraint>,
    title: String,
) -> Table<'a> {
    Table::new(rows, widths)
        .header(Row::new(header.to_vec()).bold().underlined())
        .row_highlight_style(Style::new().reversed())
        .block(Block::bordered().title(title))
}

fn state(row: usize) -> TableState {
    TableState::default().with_selected(Some(row))
}

/// A duration, short: "3.2s", "4m10s", "2h05m".
pub fn short_duration(seconds: f64) -> String {
    if seconds < 60.0 {
        format!("{seconds:.1}s")
    } else if seconds < 3600.0 {
        format!("{}m{:02}s", seconds as u64 / 60, seconds as u64 % 60)
    } else {
        format!("{}h{:02}m", seconds as u64 / 3600, seconds as u64 / 60 % 60)
    }
}

/// Bytes, short: "512B", "3.1MiB".
pub fn short_bytes(bytes: i64) -> String {
    let mut value = bytes as f64;
    for unit in ["B", "KiB", "MiB", "GiB"] {
        if value < 1024.0 {
            return if unit == "B" {
                format!("{bytes}B")
            } else {
                format!("{value:.1}{unit}")
            };
        }
        value /= 1024.0;
    }
    format!("{value:.1}TiB")
}

/// A time in milliseconds since the epoch, as "HH:MM:SS" (UTC) and how long ago.
fn clock(ms: i64) -> String {
    let time = UNIX_EPOCH + Duration::from_millis(ms.max(0) as u64);
    let seconds = time
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let ago = SystemTime::now()
        .duration_since(time)
        .unwrap_or_default()
        .as_secs_f64();
    format!(
        "{:02}:{:02}:{:02} ({} ago)",
        seconds / 3600 % 24,
        seconds / 60 % 60,
        seconds % 60,
        short_duration(ago)
    )
}

fn topology(frame: &mut Frame, app: &App, area: Rect) {
    let [left, right] =
        Layout::horizontal([Constraint::Percentage(55), Constraint::Percentage(45)]).areas(area);
    let rows: Vec<Row> = app
        .snapshot
        .servers
        .iter()
        .map(|server| {
            let (status, color) = match (&server.info, &server.error) {
                (None, _) => ("down", Color::Red),
                (Some(_), Some(_)) => ("partial", Color::Yellow),
                (Some(_), None) => ("up", Color::Green),
            };
            let info = server.info.clone().unwrap_or_default();
            let blocked = server.waiters.iter().filter(|w| w.kind == "waiter").count();
            Row::new(vec![
                Cell::from(server.node.clone()).bold(),
                Cell::from(status).fg(color),
                Cell::from(info.backend),
                Cell::from(server.clients.len().to_string()),
                Cell::from((server.files.memory.len() + server.files.fs.len()).to_string()),
                Cell::from(blocked.to_string()).fg(if blocked > 0 {
                    Color::Yellow
                } else {
                    Color::Reset
                }),
                Cell::from(short_duration(info.uptime_s)),
                Cell::from(if server.direct {
                    "direct".to_string()
                } else {
                    "relayed".to_string()
                }),
            ])
        })
        .collect();
    let workflow = app
        .snapshot
        .servers
        .iter()
        .find_map(|s| s.info.as_ref().map(|i| i.workflow.clone()))
        .unwrap_or_default();
    frame.render_stateful_widget(
        table(
            rows,
            &[
                "server", "state", "backend", "apps", "files", "blocked", "uptime", "reached",
            ],
            vec![
                Constraint::Min(10),
                Constraint::Length(7),
                Constraint::Length(8),
                Constraint::Length(5),
                Constraint::Length(6),
                Constraint::Length(8),
                Constraint::Length(8),
                Constraint::Length(8),
            ],
            format!(" workflow {workflow} "),
        ),
        left,
        &mut state(app.row()),
    );

    // The mesh: what each server measured to each other, and the tailnet paths
    let mut lines: Vec<Line> = Vec::new();
    if app.links.is_empty() {
        lines.push(Line::from("no measure yet: press m").dim());
    }
    for link in &app.links {
        lines.push(link_line(link));
    }
    let tailnet: Vec<Line> = app
        .snapshot
        .servers
        .iter()
        .flat_map(|server| {
            server
                .peers
                .iter()
                .flat_map(|peers| peers.tailnet_links())
                .map(|link| {
                    let path = if !link.direct.is_empty() {
                        Span::from(format!("direct {}", link.direct)).fg(Color::Green)
                    } else if !link.relay.is_empty() {
                        Span::from(format!("relay {}", link.relay)).fg(Color::Yellow)
                    } else {
                        Span::from("no path").fg(Color::Red)
                    };
                    Line::from(vec![
                        Span::from(format!("{} → {} ", server.node, link.peer)),
                        path,
                        Span::from(format!(
                            "  rx {} tx {}",
                            short_bytes(link.rx_bytes as i64),
                            short_bytes(link.tx_bytes as i64)
                        ))
                        .dim(),
                    ])
                })
                .collect::<Vec<_>>()
        })
        .collect();
    if !tailnet.is_empty() {
        lines.push(Line::from(""));
        lines.push(Line::from("tailnet paths").bold());
        lines.extend(tailnet);
    }
    if !app.snapshot.headscale.is_empty() {
        lines.push(Line::from(""));
        lines.push(Line::from("headscale nodes").bold());
        for node in &app.snapshot.headscale {
            lines.push(Line::from(vec![
                Span::from(if node.online { "● " } else { "○ " }).fg(if node.online {
                    Color::Green
                } else {
                    Color::Red
                }),
                Span::from(format!("{} {}", node.name, node.addresses.join(" "))),
                Span::from(if node.online {
                    String::new()
                } else {
                    format!("  last seen {}", node.last_seen)
                })
                .dim(),
            ]));
        }
    }
    frame.render_widget(
        Paragraph::new(lines).block(Block::bordered().title(" links ")),
        right,
    );
}

fn link_line(link: &Link) -> Line<'static> {
    let mut spans = vec![Span::from(format!("{} → {}  ", link.from, link.to))];
    if let Some(ping) = &link.ping {
        spans.push(Span::from(format!("{:.2} ms", ping.rtt_us_median / 1000.0)).fg(Color::Cyan));
    }
    if let Some(probe) = &link.probe {
        spans.push(Span::from(format!("  {:.1} Mbit/s", probe.mbit_s)).fg(Color::Magenta));
    }
    if let Some(error) = &link.error {
        spans.push(Span::from(error.clone()).fg(Color::Red));
    }
    Line::from(spans)
}

fn servers(frame: &mut Frame, app: &App, area: Rect) {
    let [left, right] =
        Layout::horizontal([Constraint::Length(28), Constraint::Min(20)]).areas(area);
    let rows: Vec<Row> = app
        .snapshot
        .servers
        .iter()
        .map(|server| Row::new(vec![server.node.clone()]))
        .collect();
    frame.render_stateful_widget(
        table(
            rows,
            &["server"],
            vec![Constraint::Min(10)],
            " servers ".into(),
        ),
        left,
        &mut state(app.row()),
    );
    let Some(server) = app.snapshot.servers.get(app.row()) else {
        return;
    };
    let mut lines = vec![Line::from(format!("reached through {}", server.via))];
    if let Some(info) = &server.info {
        for (key, value) in [
            ("version", info.version.clone()),
            ("workflow", info.workflow.clone()),
            ("backend", info.backend.clone()),
            ("discovery", info.discovery.clone()),
            ("pid", info.pid.to_string()),
            ("uptime", short_duration(info.uptime_s)),
            ("fs root", info.root.clone()),
            ("clients", info.clients.to_string()),
            ("files", info.files.to_string()),
            ("waiters", info.waiters.to_string()),
            ("threads", info.threads.to_string()),
        ] {
            lines.push(Line::from(vec![
                Span::from(format!("{key:>10}  ")).dim(),
                Span::from(value),
            ]));
        }
    }
    if let Some(peers) = &server.peers {
        lines.push(Line::from(vec![
            Span::from("     peers  ").dim(),
            Span::from(peers.nodes.join(", ")),
        ]));
        if let Some(error) = &peers.status_error {
            lines.push(Line::from(format!("network status: {error}")).fg(Color::Red));
        }
    }
    if let Some(error) = &server.error {
        lines.push(Line::from(""));
        lines.push(Line::from(error.clone()).fg(Color::Red));
    }
    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .block(Block::bordered().title(format!(" {} ", server.node))),
        right,
    );
}

fn apps(frame: &mut Frame, app: &App, area: Rect) {
    if app.show_history {
        let mut rows: Vec<(i64, Row)> = Vec::new();
        for server in &app.snapshot.servers {
            for entry in &server.history {
                if !app.matches(&format!("{} {} {}", server.node, entry.app, entry.kind)) {
                    continue;
                }
                rows.push((
                    entry.connected_ms,
                    Row::new(vec![
                        Cell::from(server.node.clone()),
                        Cell::from(entry.app.clone()).bold(),
                        Cell::from(client_kind_label(&entry.kind, &entry.variant)),
                        Cell::from(entry.pid.to_string()),
                        Cell::from(entry.tid.to_string()),
                        Cell::from(clock(entry.connected_ms)),
                        match entry.disconnected_ms {
                            Some(ms) => Cell::from(clock(ms)).dim(),
                            None => Cell::from("connected").fg(Color::Green),
                        },
                    ]),
                ));
            }
        }
        rows.sort_by_key(|row| std::cmp::Reverse(row.0));
        frame.render_stateful_widget(
            table(
                rows.into_iter().map(|(_, row)| row).collect(),
                &[
                    "server",
                    "app",
                    "through",
                    "pid",
                    "tid",
                    "connected",
                    "left",
                ],
                vec![
                    Constraint::Min(8),
                    Constraint::Min(10),
                    Constraint::Length(16),
                    Constraint::Length(8),
                    Constraint::Length(8),
                    Constraint::Length(22),
                    Constraint::Length(22),
                ],
                " history of the apps (h: connected now) ".into(),
            ),
            area,
            &mut state(app.row()),
        );
        return;
    }
    let mut rows = Vec::new();
    for server in &app.snapshot.servers {
        for client in &server.clients {
            if !app.matches(&format!("{} {} {}", server.node, client.app, client.kind)) {
                continue;
            }
            rows.push(Row::new(vec![
                Cell::from(server.node.clone()),
                Cell::from(client.app.clone()).bold(),
                Cell::from(client_kind_label(&client.kind, &client.variant)).fg(Color::Cyan),
                Cell::from(client.pid.to_string()),
                Cell::from(client.tid.to_string()),
                Cell::from(client.produced.len().to_string()),
                Cell::from(client.produced.join(" ")).dim(),
            ]));
        }
    }
    frame.render_stateful_widget(
        table(
            rows,
            &[
                "server", "app", "through", "pid", "tid", "produces", "files",
            ],
            vec![
                Constraint::Min(8),
                Constraint::Min(10),
                Constraint::Length(16),
                Constraint::Length(8),
                Constraint::Length(8),
                Constraint::Length(8),
                Constraint::Min(10),
            ],
            " apps connected now (h: history) ".into(),
        ),
        area,
        &mut state(app.row()),
    );
}

fn files(frame: &mut Frame, app: &App, area: Rect) {
    let mut rows = Vec::new();
    let mut truncated = false;
    for server in &app.snapshot.servers {
        truncated |= server.files.truncated;
        for file in &server.files.memory {
            if !app.matches(&format!("{} {}", server.node, file.path)) {
                continue;
            }
            rows.push(Row::new(vec![
                Cell::from(server.node.clone()),
                Cell::from(file.path.clone()).bold(),
                Cell::from("mem"),
                Cell::from(if file.directory {
                    "dir".into()
                } else {
                    short_bytes(file.size)
                }),
                Cell::from(short_bytes(file.stored)),
                committed(file.committed),
                Cell::from(file.home.clone()),
                Cell::from(file.open.len().to_string()),
            ]));
        }
        for file in &server.files.fs {
            if !app.matches(&format!("{} {}", server.node, file.path)) {
                continue;
            }
            rows.push(Row::new(vec![
                Cell::from(server.node.clone()),
                Cell::from(file.path.clone()).bold(),
                Cell::from("fs"),
                Cell::from(if file.directory {
                    "dir".into()
                } else {
                    short_bytes(file.size)
                }),
                Cell::from(""),
                committed(file.committed),
                Cell::from(server.node.clone()),
                Cell::from(""),
            ]));
        }
    }
    frame.render_stateful_widget(
        table(
            rows,
            &[
                "server", "path", "variant", "size", "stored", "state", "home", "open",
            ],
            vec![
                Constraint::Min(8),
                Constraint::Min(20),
                Constraint::Length(7),
                Constraint::Length(10),
                Constraint::Length(10),
                Constraint::Length(10),
                Constraint::Min(8),
                Constraint::Length(5),
            ],
            if truncated {
                " files (truncated: filter to see the rest) ".into()
            } else {
                " files ".into()
            },
        ),
        area,
        &mut state(app.row()),
    );
}

fn committed(committed: bool) -> Cell<'static> {
    if committed {
        Cell::from("committed").fg(Color::Green)
    } else {
        Cell::from("open").fg(Color::Yellow)
    }
}

fn blocked(frame: &mut Frame, app: &App, area: Rect) {
    let rows: Vec<Row> = app
        .waiters()
        .into_iter()
        .map(|(node, waiter)| {
            let style = if waiter.released {
                Style::new().add_modifier(Modifier::DIM)
            } else if waiter.seconds > 30.0 {
                Style::new().fg(Color::Red)
            } else {
                Style::new()
            };
            Row::new(vec![
                Cell::from(node),
                Cell::from(waiter.app.clone().unwrap_or_else(|| "-".into())).bold(),
                Cell::from(if waiter.client >= 0 {
                    waiter.client.to_string()
                } else {
                    "server".into()
                }),
                Cell::from(waiter.request().to_string()),
                Cell::from(waiter.path().unwrap_or("").to_string()),
                Cell::from(waiter.waits_for().to_string()),
                Cell::from(short_duration(waiter.seconds)),
                Cell::from(if waiter.released {
                    "released"
                } else if waiter.releasable {
                    "r: release"
                } else {
                    "c: commit"
                }),
                Cell::from(waiter.id.to_string()).dim(),
            ])
            .style(style)
        })
        .collect();
    frame.render_stateful_widget(
        table(
            rows,
            &[
                "server",
                "app",
                "thread",
                "request",
                "path",
                "waits for",
                "since",
                "action",
                "id",
            ],
            vec![
                Constraint::Min(8),
                Constraint::Min(10),
                Constraint::Length(8),
                Constraint::Length(15),
                Constraint::Min(16),
                Constraint::Min(14),
                Constraint::Length(7),
                Constraint::Length(10),
                Constraint::Length(5),
            ],
            " blocked apps ".into(),
        ),
        area,
        &mut state(app.row()),
    );
}

fn links(frame: &mut Frame, app: &App, area: Rect) {
    let nodes: Vec<String> = app
        .snapshot
        .servers
        .iter()
        .map(|s| s.node.clone())
        .collect();
    let mut header = vec!["from \\ to".to_string()];
    header.extend(nodes.iter().cloned());
    let rows: Vec<Row> = nodes
        .iter()
        .map(|from| {
            let mut cells = vec![Cell::from(from.clone()).bold()];
            for to in &nodes {
                let cell = if from == to {
                    Cell::from("·").dim()
                } else {
                    match app.links.iter().find(|l| &l.from == from && &l.to == to) {
                        None => Cell::from("-").dim(),
                        Some(link) if link.error.is_some() => Cell::from("error").fg(Color::Red),
                        Some(link) => Cell::from(Text::from(vec![
                            Line::from(link.ping.as_ref().map_or(String::new(), |p| {
                                format!("{:.2} ms", p.rtt_us_median / 1000.0)
                            }))
                            .fg(Color::Cyan),
                            Line::from(
                                link.probe
                                    .as_ref()
                                    .map_or(String::new(), |p| format!("{:.1} Mbit/s", p.mbit_s)),
                            )
                            .fg(Color::Magenta),
                        ])),
                    }
                };
                cells.push(cell);
            }
            Row::new(cells).height(2)
        })
        .collect();
    let widths = std::iter::repeat_n(Constraint::Min(14), nodes.len() + 1).collect();
    let header: Vec<&str> = header.iter().map(String::as_str).collect();
    let [matrix, errors] =
        Layout::vertical([Constraint::Min(4), Constraint::Length(6)]).areas(area);
    frame.render_widget(
        table(
            rows,
            &header,
            widths,
            format!(
                " latency (median of 5 round trips) and bandwidth ({}), over the backend: m to measure ",
                short_bytes(app.probe_bytes as i64)
            ),
        ),
        matrix,
    );
    let lines: Vec<Line> = app
        .links
        .iter()
        .filter(|l| l.error.is_some())
        .map(link_line)
        .collect();
    frame.render_widget(
        Paragraph::new(lines).block(Block::bordered().title(" errors ")),
        errors,
    );
}

fn events(frame: &mut Frame, app: &App, area: Rect) {
    let rows: Vec<Row> = app
        .events
        .iter()
        .rev()
        .filter(|event| app.matches(&format!("{} {}", event.node, event.text)))
        .map(|event| {
            let ms = event
                .when
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as i64;
            Row::new(vec![
                Cell::from(clock(ms)).dim(),
                Cell::from(event.node.clone()),
                Cell::from(event.text.clone()),
            ])
        })
        .collect();
    frame.render_stateful_widget(
        table(
            rows,
            &["when (UTC)", "server", "what"],
            vec![
                Constraint::Length(24),
                Constraint::Length(14),
                Constraint::Min(20),
            ],
            " events, newest first ".into(),
        ),
        area,
        &mut state(app.row()),
    );
}

fn console(frame: &mut Frame, app: &App, area: Rect) {
    let mut lines: Vec<Line> = vec![
        Line::from("Type : and then <server> <request> [arguments], e.g. \"node1 PING node2 10\".")
            .dim(),
        Line::from("COMMIT and RELEASE ask first. \"help\" lists the requests and the servers.")
            .dim(),
        Line::from(""),
    ];
    let start = app.row().min(app.replies.len());
    for (title, text, ok) in app.replies.iter().skip(start) {
        lines.push(Line::from(format!("» {title}")).fg(if *ok {
            Color::Green
        } else {
            Color::Red
        }));
        lines.extend(text.lines().map(|l| Line::from(l.to_string())));
        lines.push(Line::from(""));
    }
    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .block(Block::bordered().title(" console ")),
        area,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::poller::Update;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    #[test]
    fn durations_and_sizes_are_short() {
        assert_eq!(short_duration(3.25), "3.2s");
        assert_eq!(short_duration(250.0), "4m10s");
        assert_eq!(short_duration(7500.0), "2h05m");
        assert_eq!(short_bytes(512), "512B");
        assert_eq!(short_bytes(3 * 1024 * 1024 + 100_000), "3.1MiB");
    }

    #[test]
    fn every_view_draws_with_and_without_servers() {
        let server = crate::monitor::tests::FakeServer::start("a", &["b"]);
        let mut monitor =
            crate::monitor::Monitor::new(vec![server.target()], Duration::from_secs(5));
        let snapshot = monitor.snapshot();
        let links = monitor.measure(&monitor.nodes(), 2, 1000);
        for filled in [false, true] {
            let mut app = App::new(4 << 20);
            if filled {
                app.update(Update::Snapshot(Box::new(snapshot.clone())));
                app.update(Update::Links(links.clone()));
                app.console_command("help");
            }
            for tab in Tab::ALL {
                app.tab = tab;
                for history in [false, true] {
                    app.show_history = history;
                    let mut terminal = Terminal::new(TestBackend::new(140, 30)).unwrap();
                    terminal.draw(|frame| draw(frame, &app)).unwrap();
                    let screen = format!("{:?}", terminal.backend().buffer());
                    assert!(screen.contains(tab.title()));
                    if filled && tab == Tab::Apps && !history {
                        assert!(screen.contains("PyCAPIO"), "{screen}");
                    }
                    if filled && tab == Tab::Links {
                        assert!(screen.contains("0.15 ms"));
                    }
                }
            }
        }
    }
}
