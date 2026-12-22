//! How the interface is drawn.

use std::f64::consts::{PI, TAU};

use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Layout, Margin, Position, Rect};
use ratatui::style::{Color, Style};
use ratatui::symbols::Marker;
use ratatui::text::{Line, Span};
use ratatui::widgets::canvas::{Canvas, Line as Stroke};
use ratatui::widgets::{
    Block, BorderType, Clear, Paragraph, Scrollbar, ScrollbarOrientation, ScrollbarState, Sparkline,
};
use serde_json::Value;

use crate::app::{App, Hits, Input, List, Pending, Popup, Tab};
use crate::console::LineEdit;
use crate::content::{Content, Glyph};
use crate::format::{self, Clip, clip};
use crate::locate::{Field, Locate};
use crate::table::GAP;
use crate::theme::{
    ACCENT, BAD, BG, BORDER, BRIGHT, FAINT, GOOD, HOT, MUTED, RAISED, SELECTED, SELECTED_IDLE,
    TEXT, WARN, base, bold, fg, latency,
};
use crate::views;

/// Draw the whole interface.
pub fn draw(frame: &mut Frame, app: &mut App) {
    let area = frame.area();
    app.hits = Hits::default();
    if app.toast.as_ref().is_some_and(|toast| toast.is_over()) {
        app.toast = None;
    }
    frame.render_widget(Block::new().style(base()), area);
    if area.width < 40 || area.height < 10 {
        frame.render_widget(
            Paragraph::new("The terminal is too small").style(base()),
            area,
        );
        return;
    }
    let [top, tabs, body, footer] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(1),
        Constraint::Length(1),
    ])
    .areas(area);
    draw_top(frame, app, top);
    draw_tabs(frame, app, tabs);
    if app.is_waiting() && app.tab != Tab::Console {
        draw_connecting(frame, app, body);
    } else {
        match app.tab {
            Tab::Overview => draw_overview(frame, app, body),
            Tab::Links => draw_links(frame, app, body),
            Tab::Console => draw_console(frame, app, body),
            _ => draw_list_view(frame, app, body),
        }
    }
    draw_footer(frame, app, footer);
    draw_popup(frame, app, area);
    draw_messages(frame, app, body);
}

fn span(text: impl Into<String>, color: Color) -> Span<'static> {
    Span::styled(text.into(), fg(color))
}

fn strong(text: impl Into<String>, color: Color) -> Span<'static> {
    Span::styled(text.into(), bold(color))
}

fn panel(title: Line<'static>) -> Block<'static> {
    Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(fg(BORDER))
        .title(title)
        .style(base())
}

fn title(text: &str) -> Line<'static> {
    Line::from(strong(format!(" {text} "), BRIGHT))
}

/// `line` in lines of at most `width` columns, broken between words where it can.
fn wrap(line: &Line<'static>, width: usize) -> Vec<Line<'static>> {
    if line.width() <= width || width == 0 {
        return vec![line.clone()];
    }
    let chars: Vec<(char, Style)> = line
        .spans
        .iter()
        .flat_map(|span| span.content.chars().map(|c| (c, span.style)))
        .collect();
    let columns = |c: char| unicode_width::UnicodeWidthChar::width(c).unwrap_or(0);
    let mut lines = Vec::new();
    let mut start = 0;
    while start < chars.len() {
        let mut end = start;
        let mut used = 0;
        while end < chars.len() && used + columns(chars[end].0) <= width {
            used += columns(chars[end].0);
            end += 1;
        }
        let mut next = end.max(start + 1);
        if end < chars.len() {
            // break at the last space, unless that leaves most of the line empty
            if let Some(space) = (start + width / 3..=end).rev().find(|&i| chars[i].0 == ' ') {
                end = space;
                next = space + 1;
            }
        }
        let mut spans: Vec<Span<'static>> = Vec::new();
        for (c, style) in &chars[start..end.max(start + usize::from(end == start && next == end))] {
            match spans.last_mut() {
                Some(last) if last.style == *style => last.content.to_mut().push(*c),
                _ => spans.push(Span::styled(c.to_string(), *style)),
            }
        }
        lines.push(Line::from(spans));
        start = next;
    }
    lines
}

fn wrap_all(lines: &[Line<'static>], width: usize) -> Vec<Line<'static>> {
    lines.iter().flat_map(|line| wrap(line, width)).collect()
}

// ---- the frame around the views

fn draw_top(frame: &mut Frame, app: &App, area: Rect) {
    let info = app.snapshot.servers.iter().find_map(|s| s.info.as_ref());
    let live = app.live_nodes().len();
    let down = app.snapshot.servers.len() - live + app.lost.len();
    let apps: usize = app.snapshot.servers.iter().map(|s| s.clients.len()).sum();
    let blocked = app.blocked();
    let mut spans = vec![strong(" CAPIO ", ACCENT)];
    if let Some(info) = info {
        spans.push(strong(info.workflow.clone(), BRIGHT));
        spans.push(span(format!("  {}", info.backend), MUTED));
    }
    if live > 0 {
        spans.push(span("   ● ", GOOD));
        spans.push(span(format::count(live, "server"), TEXT));
    }
    if down > 0 {
        spans.push(span(format!("   ● {down} down"), BAD));
    }
    if live > 0 {
        spans.push(span(format!("   {}", format::count(apps, "app")), TEXT));
    }
    if blocked > 0 {
        spans.push(span(format!("   ◷ {blocked} blocked"), WARN));
    }
    let left = Line::from(spans);

    let mut spans = Vec::new();
    if let Some(scope) = &app.scope {
        let chip = format!(" only {scope} ");
        spans.push(Span::styled(chip, Style::new().fg(BG).bg(ACCENT)));
        spans.push(Span::raw("  "));
    }
    if app.paused {
        spans.push(Span::styled(" PAUSED ", Style::new().fg(BG).bg(WARN)));
    } else if app.snapshot.taken.is_some() && live == 0 {
        spans.push(strong("no server answers", BAD));
    } else if let Some(age) = views::age(app) {
        // only worth a colour when the refresh is late
        let late = age > app.interval.as_secs_f64() * 3.0 + 1.0;
        let text = if late {
            format!("last answer {} ago", format::duration(age))
        } else {
            "live".to_string()
        };
        spans.push(span(text, if late { WARN } else { GOOD }));
    }
    spans.push(Span::raw(" "));
    let right = Line::from(spans);
    let room = (area.width as usize).saturating_sub(right.width() + 1);
    frame.render_widget(clip(&left, room, Clip::End), area);
    frame.render_widget(Paragraph::new(right).alignment(Alignment::Right), {
        let width = area.width.saturating_sub(left.width().min(room) as u16);
        Rect::new(area.right() - width, area.y, width, 1)
    });
}

fn draw_tabs(frame: &mut Frame, app: &mut App, area: Rect) {
    frame.render_widget(Block::new().style(Style::new().bg(RAISED)), area);
    let narrow = area.width < 90;
    let mut x = area.x;
    for (index, tab) in Tab::ALL.into_iter().enumerate() {
        let active = tab == app.tab;
        let background = if active { SELECTED } else { RAISED };
        let mut spans = vec![Span::raw(" ")];
        if !narrow {
            spans.push(span(format!("{} ", index + 1), MUTED));
        }
        spans.push(if active {
            strong(tab.title(), BRIGHT)
        } else {
            span(tab.title(), TEXT)
        });
        if tab == Tab::Blocked && app.blocked() > 0 {
            spans.push(strong(format!(" {}", app.blocked()), WARN));
        }
        spans.push(Span::raw(" "));
        let line = Line::from(spans).style(Style::new().bg(background));
        let width = (line.width() as u16).min(area.right().saturating_sub(x));
        let cell = Rect::new(x, area.y, width, 1);
        frame.render_widget(line, cell);
        app.hits.tabs.push((cell, tab));
        x += width;
    }
}

/// The keys that do something now, the most useful first.
fn hints(app: &App) -> Vec<(&'static str, &'static str)> {
    match (&app.popup, app.input) {
        (Some(Popup::Confirm(_)), _) => {
            return vec![("y Enter", "yes, do it"), ("n Esc", "cancel")];
        }
        (Some(Popup::Locate(_)), _) => {
            return vec![
                ("Enter", "connect"),
                ("Ctrl-S", "start the server here"),
                ("Tab", "complete the path"),
                ("↑↓", "other field"),
                ("Esc", "just wait"),
            ];
        }
        (Some(Popup::Content(_)), _) => {
            return vec![
                ("Esc", "close"),
                ("↑↓ PgUp PgDn", "move"),
                ("Home End", "the start, the end"),
                ("R", "read again"),
            ];
        }
        (Some(Popup::Detail), _) => {
            let mut hints = vec![("Esc", "close"), ("↑↓", "scroll")];
            hints.extend_from_slice(match app.tab {
                Tab::Blocked => &[("r", "release"), ("c", "commit file"), ("v", "view file")],
                Tab::Files => &[("v", "view content"), ("c", "commit")],
                Tab::Links => &[("m", "measure")],
                _ => &[],
            });
            return hints;
        }
        (Some(_), _) => return vec![("Esc", "close"), ("↑↓", "scroll")],
        (None, Input::Filter) => {
            return vec![
                ("Enter", "keep the filter"),
                ("Esc", "clear it"),
                ("↑↓", "select"),
            ];
        }
        (None, Input::Console) => {
            return vec![
                ("Enter", "send"),
                ("Tab", "complete"),
                ("↑↓", "older lines"),
                ("PgUp/PgDn", "scroll"),
                ("Esc", "leave the prompt"),
            ];
        }
        (None, Input::None) => {}
    }
    if app.is_waiting() && app.tab != Tab::Console {
        return vec![("o", "say where CAPIO is"), ("R", "try again now")];
    }
    let mut hints = match app.tab {
        Tab::Overview => vec![
            ("Enter", "details"),
            ("g", "config"),
            ("f", "only this server"),
            ("m", "measure links"),
        ],
        Tab::Apps => vec![
            ("Enter", "details"),
            (
                "h",
                if app.show_history {
                    "connected now"
                } else {
                    "history"
                },
            ),
        ],
        Tab::Files => vec![
            ("v", "view content"),
            ("c", "commit"),
            ("Space", "mark"),
            ("Enter", "details"),
        ],
        Tab::Blocked => vec![
            ("r", "release"),
            ("c", "commit file"),
            ("v", "view file"),
            ("Space", "mark"),
            ("Enter", "details"),
        ],
        Tab::Links => vec![("↑↓", "select a link"), ("m", "measure")],
        Tab::Events => vec![("Enter", "details")],
        Tab::Console => vec![("i", "type a request"), ("↑↓", "scroll")],
    };
    if app.list().is_some() {
        hints.push(("/", "filter"));
        hints.push(("s", "sort"));
        if app.tab != Tab::Overview {
            hints.push((
                "f",
                if app.scope.is_some() {
                    "every server"
                } else {
                    "only this server"
                },
            ));
        }
    }
    if !app.filter.is_empty() || app.scope.is_some() {
        hints.push(("Esc", "show all"));
    }
    hints.push(("p", if app.paused { "go on" } else { "pause" }));
    hints
}

fn draw_footer(frame: &mut Frame, app: &App, area: Rect) {
    let end = Line::from(vec![
        strong("? ", ACCENT),
        span("help  ", MUTED),
        strong("q ", ACCENT),
        span("quit ", MUTED),
    ]);
    let show_end = app.popup.is_none() && app.input == Input::None;
    let mut room = area.width as usize;
    if show_end {
        room -= end.width();
    }
    let mut spans = vec![Span::raw(" ")];
    let mut used = 1;
    for (key, what) in hints(app) {
        let hint = [
            strong(format!("{key} "), ACCENT),
            span(format!("{what}  "), MUTED),
        ];
        let width: usize = hint.iter().map(Span::width).sum();
        if used + width > room {
            break;
        }
        used += width;
        spans.extend(hint);
    }
    frame.render_widget(Line::from(spans), area);
    if show_end {
        let width = end.width() as u16;
        frame.render_widget(end, Rect::new(area.right() - width, area.y, width, 1));
    }
}

/// A sign that turns while something is going on.
fn spinner() -> &'static str {
    const TURN: [&str; 8] = ["⣷ ", "⣯ ", "⣟ ", "⡿ ", "⢿ ", "⣻ ", "⣽ ", "⣾ "];
    TURN[(format::now_ms() / 100).rem_euclid(8) as usize]
}

/// The boxes at the bottom right: what was just done, and above it the measure that is going on.
fn draw_messages(frame: &mut Frame, app: &App, mut area: Rect) {
    if let Some(toast) = &app.toast {
        let (mark, color) = match (toast.busy, toast.ok) {
            (true, _) => (spinner(), ACCENT),
            (_, true) => ("✓ ", GOOD),
            (_, false) => ("✗ ", BAD),
        };
        let line = Line::from(vec![strong(mark, color), span(&toast.text, BRIGHT)]);
        area.height -= draw_message(frame, line, color, area);
    }
    if let Some(measuring) = &app.measuring {
        const BAR: usize = 12;
        let full = BAR * measuring.done / measuring.total.max(1);
        let mut line = Line::from(vec![
            strong(spinner(), ACCENT),
            span("Measuring the links ", BRIGHT),
            span("━".repeat(full), ACCENT),
            span("━".repeat(BAR - full), FAINT),
            span(format!(" {} of {}", measuring.done, measuring.total), TEXT),
        ]);
        if let Some((from, to)) = &measuring.link {
            line.push_span(span(format!("  {from} → {to}"), MUTED));
        }
        draw_message(frame, line, ACCENT, area);
    }
}

/// Draw a box with `line` at the bottom right of `area`: its height.
fn draw_message(frame: &mut Frame, line: Line<'static>, color: Color, area: Rect) -> u16 {
    let widest = (area.width as usize).saturating_sub(6).min(80);
    let lines = wrap(&line, widest);
    let width = lines.iter().map(Line::width).max().unwrap_or(0) as u16 + 4;
    let height = (lines.len() as u16 + 2).min(area.height);
    let place = Rect::new(
        area.right().saturating_sub(width + 1),
        area.bottom() - height,
        width,
        height,
    );
    frame.render_widget(Clear, place);
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(fg(color))
        .style(Style::new().bg(RAISED));
    let inner = block.inner(place).inner(Margin::new(1, 0));
    frame.render_widget(block, place);
    frame.render_widget(Paragraph::new(lines), inner);
    height
}

/// What shows while no server ever answered.
fn draw_connecting(frame: &mut Frame, app: &App, area: Rect) {
    let mut lines = Vec::new();
    if app.snapshot.taken.is_none() {
        lines.push(Line::from(strong("Connecting…", BRIGHT)));
        lines.extend(app.endpoints.iter().map(|e| Line::from(span(e, MUTED))));
    } else {
        lines.push(Line::from(strong("No server to watch", BAD)));
        lines.push(Line::default());
        for problem in &app.snapshot.unreachable {
            lines.extend(problem.lines().map(|line| Line::from(span(line, TEXT))));
        }
        lines.push(Line::default());
        lines.push(Line::from(span(
            "It connects by itself as soon as a server runs with its control service on. Press o to \
             start one, or run:",
            MUTED,
        )));
        lines.push(Line::from(span(
            "  capio_server -o capio.control.enabled=true capio.yaml",
            ACCENT,
        )));
    }
    let width = area.width.saturating_sub(4).min(84);
    let lines = wrap_all(&lines, width as usize - 4);
    let place = centered(area, width, lines.len() as u16 + 2);
    let block = panel(title("capio-monitor"));
    let inner = block.inner(place).inner(Margin::new(1, 0));
    frame.render_widget(block, place);
    frame.render_widget(Paragraph::new(lines), inner);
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

// ---- the lists

/// What an empty list says.
fn empty_text(app: &App) -> &'static str {
    match app.list() {
        Some(List::Servers) => "No servers",
        Some(List::Apps) => "No app is connected (h shows the ones that were)",
        Some(List::History) => "No app connected yet",
        Some(List::Files) => "No server holds a file",
        Some(List::Blocked) => "Nothing is blocked: no app waits",
        Some(List::Events) => "Nothing happened since the monitor started",
        None => "",
    }
}

fn draw_list_view(frame: &mut Frame, app: &mut App, area: Rect) {
    let (list, detail) = if area.width >= 120 {
        let side = (area.width / 3).clamp(44, 64);
        let [list, detail] =
            Layout::horizontal([Constraint::Min(1), Constraint::Length(side)]).areas(area);
        (list, Some(detail))
    } else if area.height >= 28 {
        let [list, detail] =
            Layout::vertical([Constraint::Min(1), Constraint::Length(13)]).areas(area);
        (list, Some(detail))
    } else {
        (area, None) // Enter shows the details
    };
    draw_table(frame, app, list);
    if let Some(detail) = detail {
        draw_detail(frame, app, detail);
    }
}

fn draw_detail(frame: &mut Frame, app: &App, area: Rect) {
    let (name, lines) = views::detail(app).unwrap_or_else(|| ("Details".into(), Vec::new()));
    let block = panel(title(&name));
    let inner = block.inner(area).inner(Margin::new(1, 0));
    let mut lines = wrap_all(&lines, inner.width as usize);
    if lines.len() > inner.height as usize && inner.height > 0 {
        lines.truncate(inner.height as usize - 1);
        lines.push(Line::from(span("… Enter shows the rest", FAINT)));
    }
    frame.render_widget(block, area);
    frame.render_widget(Paragraph::new(lines), inner);
}

fn draw_table(frame: &mut Frame, app: &mut App, area: Rect) {
    let name = match app.list() {
        Some(List::Servers) => "Servers",
        Some(List::Apps) => "Apps connected now",
        Some(List::History) => "Every app that connected",
        Some(List::Files) => "Files",
        Some(List::Blocked) => "Blocked apps",
        Some(List::Events) => "Events",
        None => "",
    };
    let (shown, total) = (app.table.rows.len(), app.table.total);
    let filter = app.filter.text();
    let typing = app.input == Input::Filter;
    let mut heading = title(name);
    let count = if filter.is_empty() {
        format!("{total} ")
    } else {
        format!("{shown} of {total} ")
    };
    heading.spans.push(span(count, MUTED));
    let marked = app.state().map_or(0, |state| state.marked.len());
    if marked > 0 {
        heading
            .spans
            .push(strong(format!("◆ {marked} marked "), ACCENT));
    }
    let truncated = app.list() == Some(List::Files)
        && app
            .snapshot
            .servers
            .iter()
            .any(|server| server.files.truncated);
    if truncated {
        heading
            .spans
            .push(span("(a server holds more than it lists) ", WARN));
    }
    let mut block = panel(heading);
    if typing || !filter.is_empty() {
        let style = if typing {
            Style::new().fg(BG).bg(ACCENT)
        } else {
            fg(ACCENT)
        };
        let (before, after) = app.filter.split();
        let text = format!(" / {before}{after} ");
        // the cursor goes where the title is drawn: at the right, before the corner
        let width = Span::raw(text.clone()).width() as u16;
        if typing && width + 2 < area.width {
            let x = area.right() - 1 - width + 3 + Span::raw(before).width() as u16;
            frame.set_cursor_position(Position::new(x, area.y));
        }
        block = block.title(Line::styled(text, style).right_aligned());
    }
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.height < 2 {
        return;
    }
    if app.table.rows.is_empty() {
        let text = if total > 0 {
            "Nothing matches the filter (Esc clears it)"
        } else {
            empty_text(app)
        };
        let place = centered(inner, inner.width, 1);
        let line = Paragraph::new(span(text, MUTED)).alignment(Alignment::Center);
        frame.render_widget(line, place);
        return;
    }
    let height = inner.height as usize - 1;
    app.scroll_list(height);
    let Some(state) = app.state().cloned() else {
        return;
    };
    let gutter = 2;
    let layout = app
        .table
        .layout((inner.width as usize).saturating_sub(gutter + 1));

    // the titles
    let mut x = inner.x + gutter as u16;
    for &(index, width) in &layout {
        let column = app.table.columns[index];
        let cell = Rect::new(x, inner.y, width as u16, 1).intersection(inner);
        let sorted = state.sort == index;
        let arrow = match (sorted, state.descending) {
            (false, _) => "",
            (true, true) => " ▼",
            (true, false) => " ▲",
        };
        let color = if sorted { ACCENT } else { MUTED };
        let line = Line::from(strong(format!("{}{arrow}", column.title), color));
        let alignment = if column.right {
            Alignment::Right
        } else {
            Alignment::Left
        };
        frame.render_widget(Paragraph::new(line).alignment(alignment), cell);
        app.hits.columns.push((cell, index));
        x += (width + GAP) as u16;
    }

    let rows = Rect::new(inner.x, inner.y + 1, inner.width, inner.height - 1);
    app.hits.rows = Some((rows, state.offset));
    for (line, (index, row)) in app
        .table
        .rows
        .iter()
        .enumerate()
        .skip(state.offset)
        .take(height)
        .enumerate()
    {
        let y = rows.y + line as u16;
        let selected = index == state.index;
        if selected {
            let style = Style::new().bg(SELECTED);
            frame.render_widget(
                Block::new().style(style),
                Rect::new(rows.x, y, rows.width, 1),
            );
        }
        if state.marked.contains(&row.key) {
            frame.render_widget(strong("◆", ACCENT), Rect::new(rows.x, y, 1, 1));
        }
        let mut x = rows.x + gutter as u16;
        for &(index, width) in &layout {
            let column = app.table.columns[index];
            let mut text = clip(&row.cells[index].line, width, column.clip);
            if selected {
                for span in &mut text.spans {
                    if matches!(span.style.fg, Some(MUTED | FAINT)) {
                        span.style.fg = Some(TEXT); // grey does not read on the selection
                    }
                }
            }
            let cell = Rect::new(x, y, width as u16, 1).intersection(rows);
            let alignment = if column.right {
                Alignment::Right
            } else {
                Alignment::Left
            };
            frame.render_widget(Paragraph::new(text).alignment(alignment), cell);
            x += (width + GAP) as u16;
        }
    }
    draw_scrollbar(frame, rows, state.offset, height, shown);
}

fn draw_scrollbar(frame: &mut Frame, area: Rect, offset: usize, height: usize, rows: usize) {
    if rows <= height || area.is_empty() {
        return;
    }
    let mut state = ScrollbarState::new(rows - height + 1)
        .position(offset)
        .viewport_content_length(height);
    let bar = Scrollbar::new(ScrollbarOrientation::VerticalRight)
        .begin_symbol(None)
        .end_symbol(None)
        .track_symbol(None)
        .thumb_symbol("▐")
        .thumb_style(fg(MUTED));
    frame.render_stateful_widget(bar, area, &mut state);
}

// ---- the overview

fn draw_overview(frame: &mut Frame, app: &mut App, area: Rect) {
    let columns = if area.width >= 110 {
        let [left, right] =
            Layout::horizontal([Constraint::Percentage(56), Constraint::Percentage(44)])
                .areas(area);
        let events = (right.height / 3).clamp(4, 14);
        let [map, activity] =
            Layout::vertical([Constraint::Min(8), Constraint::Length(events)]).areas(right);
        draw_map(frame, app, map);
        draw_activity(frame, app, activity);
        left
    } else {
        area
    };
    // the servers take most of the room, what is known of the selected one the rest
    let about = (columns.height * 3 / 10).clamp(6, 12);
    let [list, detail] =
        Layout::vertical([Constraint::Min(6), Constraint::Length(about)]).areas(columns);
    draw_table(frame, app, list);
    if detail.height > 3 {
        draw_detail(frame, app, detail);
    }
}

/// The colour of a link in the map: the path of the tailnet if there is one, or its latency.
fn link_color(app: &App, from: &str, to: &str) -> Color {
    if let Some(link) = views::tailnet_link(app, from, to) {
        return if !link.direct.is_empty() {
            GOOD
        } else if !link.relay.is_empty() {
            HOT
        } else {
            MUTED
        };
    }
    app.links
        .get(&(from.to_string(), to.to_string()))
        .and_then(|record| record.link.ping.as_ref())
        .map_or(MUTED, |ping| latency(ping.rtt_us_median))
}

/// The servers around a circle, with the links of the selected one lit.
fn draw_map(frame: &mut Frame, app: &App, area: Rect) {
    let nodes: Vec<String> = app
        .snapshot
        .servers
        .iter()
        .map(|s| s.node.clone())
        .collect();
    let selected = app.selected().unwrap_or_default().to_string();
    let tailnet = nodes.iter().any(|a| {
        nodes
            .iter()
            .any(|b| views::tailnet_link(app, a, b).is_some())
    });
    let mut block = panel(title("Map"));
    if nodes.len() > 1 {
        let legend = if tailnet {
            vec![span(" ━ direct ", GOOD), span("━ relayed ", HOT)]
        } else {
            vec![
                span(" ━ <1 ms ", GOOD),
                span("━ <10 ms ", ACCENT),
                span("━ <60 ms ", WARN),
                span("━ more ", BAD),
            ]
        };
        block = block.title_bottom(Line::from(legend).right_aligned());
    }
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if nodes.is_empty() {
        let line =
            Paragraph::new(span("No server answers now", MUTED)).alignment(Alignment::Center);
        frame.render_widget(line, centered(inner, inner.width, 1));
        return;
    }
    if inner.height < 5 {
        return;
    }
    let crowded = nodes.len() > inner.height as usize;
    let widest = nodes
        .iter()
        .map(|n| n.len())
        .max()
        .unwrap_or(0)
        .clamp(12, 24) as f64
        + 2.0;
    let (width, height) = (inner.width as f64, inner.height as f64);
    let radius = (
        ((width - widest) / 2.0 - 1.0).max(1.0),
        ((height - 2.0) / 2.0 - 0.5).max(1.0),
    );
    let place = |index: usize| -> (f64, f64) {
        if nodes.len() == 1 {
            return (width / 2.0, height / 2.0);
        }
        let start = if nodes.len() == 2 { -PI } else { -PI / 2.0 };
        // a square stands on its side, not on a corner: its labels then have room
        let start = if nodes.len() == 4 {
            -PI * 3.0 / 4.0
        } else {
            start
        };
        let angle = start + TAU * index as f64 / nodes.len() as f64;
        let stretch = if nodes.len() == 4 { 1.3 } else { 1.0 };
        (
            width / 2.0 + (radius.0 * angle.cos() * stretch).clamp(-radius.0, radius.0),
            height / 2.0 + (radius.1 * angle.sin() * stretch).clamp(-radius.1, radius.1),
        )
    };
    let mut edges: Vec<(usize, usize, bool)> = Vec::new();
    for a in 0..nodes.len() {
        for b in a + 1..nodes.len() {
            edges.push((a, b, nodes[a] == selected || nodes[b] == selected));
        }
    }
    edges.sort_by_key(|edge| edge.2); // the lit ones over the others
    let canvas = Canvas::default()
        .background_color(BG)
        .marker(Marker::Braille)
        .x_bounds([0.0, width])
        .y_bounds([0.0, height])
        .paint(|context| {
            for &(a, b, lit) in &edges {
                let ((x1, y1), (x2, y2)) = (place(a), place(b));
                let color = if lit {
                    link_color(app, &nodes[a], &nodes[b])
                } else {
                    SELECTED_IDLE
                };
                context.draw(&Stroke::new(x1, height - y1, x2, height - y2, color));
                if lit {
                    context.layer();
                }
            }
        });
    frame.render_widget(canvas, inner);

    let write = |frame: &mut Frame, x: f64, y: f64, line: Line<'static>| {
        let line_width = line.width() as f64;
        let left = (x - line_width / 2.0).clamp(0.0, (width - line_width).max(0.0));
        let top = y.clamp(0.0, height - 1.0);
        let area = Rect::new(
            inner.x + left.round() as u16,
            inner.y + top as u16,
            line_width as u16,
            1,
        )
        .intersection(inner);
        frame.render_widget(Clear, area);
        frame.render_widget(Paragraph::new(line).style(base()), area);
    };
    if let Some(center) = nodes.iter().position(|node| *node == selected) {
        for other in (0..nodes.len()).filter(|&other| other != center) {
            let ping = app
                .links
                .get(&(selected.clone(), nodes[other].clone()))
                .and_then(|record| record.link.ping.as_ref());
            if let (Some(ping), false) = (ping, crowded) {
                let ((x1, y1), (x2, y2)) = (place(center), place(other));
                let us = ping.rtt_us_median;
                let text = Line::from(strong(format!(" {} ", format::latency(us)), latency(us)));
                write(frame, x1 + (x2 - x1) * 0.55, y1 + (y2 - y1) * 0.55, text);
            }
        }
    }
    for (index, node) in nodes.iter().enumerate() {
        let (x, y) = place(index);
        let server = &app.snapshot.servers[index];
        let is_selected = *node == selected;
        let color = match &server.info {
            Some(_) => GOOD,
            None if server.control_is_off() => WARN,
            None => BAD,
        };
        let dot = span(" ● ", color);
        if crowded && !is_selected {
            write(frame, x, y, Line::from(dot));
            continue;
        }
        let style = if is_selected {
            bold(BRIGHT).bg(SELECTED)
        } else {
            bold(BRIGHT)
        };
        let name = Line::from(vec![dot, Span::styled(format!("{node} "), style)]);
        write(frame, x, y - 0.5, name);
        if crowded {
            continue;
        }
        let blocked = app.waiters().filter(|(on, _)| on == node).count();
        let mut spans = vec![span(
            format!(" {} ", format::count(server.clients.len(), "app")),
            MUTED,
        )];
        if blocked > 0 {
            spans.push(span(format!("◷ {blocked} "), WARN));
        }
        write(frame, x, y + 0.5, Line::from(spans));
    }
}

fn draw_activity(frame: &mut Frame, app: &App, area: Rect) {
    let mut heading = title("Activity");
    heading.spans.push(span("blocked apps over time ", MUTED));
    let block = panel(heading);
    let inner = block.inner(area).inner(Margin::new(1, 0));
    frame.render_widget(block, area);
    let [chart, list] = Layout::vertical([
        Constraint::Length(if inner.height > 4 { 2 } else { 0 }),
        Constraint::Min(0),
    ])
    .areas(inner);
    draw_sparkline(frame, chart, app.series.iter().map(|sample| sample.1), WARN);
    let lines: Vec<Line> = app
        .events
        .iter()
        .rev()
        .filter(|event| event.node.is_empty() || app.in_scope(&event.node))
        .take(list.height as usize)
        .map(|event| {
            let (mark, _, color) = views::event_look(event.kind);
            let line = Line::from(vec![
                span(format!("{} ", format::clock(event.when)), FAINT),
                strong(format!("{mark} "), color),
                span(format!("{}  ", event.node), MUTED),
                span(event.text.clone(), TEXT),
            ]);
            clip(&line, list.width as usize, Clip::End)
        })
        .collect();
    if lines.is_empty() {
        frame.render_widget(span("Nothing happened yet", FAINT), list);
    }
    frame.render_widget(Paragraph::new(lines), list);
}

/// The last values that fit, as bars, the newest at the right.
fn draw_sparkline(frame: &mut Frame, area: Rect, values: impl Iterator<Item = u64>, color: Color) {
    if area.is_empty() {
        return;
    }
    let values: Vec<u64> = values.collect();
    let shown = &values[values.len().saturating_sub(area.width as usize)..];
    let width = shown.len() as u16;
    let place = Rect::new(area.right() - width, area.y, width, area.height);
    let bars = Sparkline::default()
        .data(shown.iter().copied())
        .style(fg(color));
    frame.render_widget(bars, place);
}

// ---- the links

fn draw_links(frame: &mut Frame, app: &mut App, area: Rect) {
    let nodes = app.live_nodes();
    let (matrix, detail) = if area.width >= 110 {
        let [matrix, detail] =
            Layout::horizontal([Constraint::Min(1), Constraint::Length(44)]).areas(area);
        (matrix, detail)
    } else {
        let [matrix, detail] =
            Layout::vertical([Constraint::Min(1), Constraint::Length(12)]).areas(area);
        (matrix, detail)
    };
    let mut heading = title("Links between the servers");
    heading.spans.push(span(
        "round trip and bandwidth over the CAPIO backend ",
        MUTED,
    ));
    let block = panel(heading);
    let inner = block.inner(matrix).inner(Margin::new(1, 0));
    frame.render_widget(block, matrix);
    draw_link_detail(frame, app, detail);
    if nodes.len() < 2 {
        let line = Paragraph::new(span(
            "A link needs two servers with their control service on",
            MUTED,
        ));
        frame.render_widget(
            line.alignment(Alignment::Center),
            centered(inner, inner.width, 1),
        );
        return;
    }
    let names = nodes
        .iter()
        .map(|n| n.len())
        .max()
        .unwrap_or(0)
        .clamp(9, 20) as u16
        + 1;
    let (cell_width, cell_height) = (names.max(13), 3);
    let columns = ((inner.width.saturating_sub(names)) / (cell_width + 1)).max(1) as usize;
    let rows = ((inner.height.saturating_sub(1)) / cell_height).max(1) as usize;
    let first = |cursor: usize, room: usize| {
        (cursor + 1)
            .saturating_sub(room)
            .min(nodes.len().saturating_sub(room))
    };
    let (from, to) = app.link;
    let (top, left) = (first(from, rows), first(to, columns));
    let name_line = |node: &str, lit: bool, width: u16| {
        let color = if lit { ACCENT } else { TEXT };
        clip(&Line::from(strong(node, color)), width as usize, Clip::End)
    };
    let corner = Rect::new(inner.x, inner.y, names, 1).intersection(inner);
    frame.render_widget(span("from ↓ to →", FAINT), corner);
    for (column, node) in nodes.iter().enumerate().skip(left).take(columns) {
        let x = inner.x + names + (column - left) as u16 * (cell_width + 1);
        let place = Rect::new(x + 1, inner.y, cell_width - 1, 1).intersection(inner);
        frame.render_widget(name_line(node, column == to, cell_width - 1), place);
    }
    for (row, source) in nodes.iter().enumerate().skip(top).take(rows) {
        let y = inner.y + 1 + (row - top) as u16 * cell_height;
        let place = Rect::new(inner.x, y, names - 1, 1).intersection(inner);
        frame.render_widget(name_line(source, row == from, names - 1), place);
        for (column, target) in nodes.iter().enumerate().skip(left).take(columns) {
            let x = inner.x + names + (column - left) as u16 * (cell_width + 1);
            let place = Rect::new(x, y, cell_width, cell_height - 1).intersection(inner);
            app.hits.cells.push((place, (row, column)));
            let background = match ((row, column) == app.link, row == column) {
                (true, _) => SELECTED,
                (_, true) => BG,
                _ => RAISED,
            };
            let lines = if row == column {
                Vec::new()
            } else {
                link_cell(app, source, target)
            };
            let cell = Paragraph::new(lines).style(Style::new().bg(background));
            frame.render_widget(cell, place);
        }
    }
    if columns < nodes.len() || rows < nodes.len() {
        let text = format!("{} servers: the arrows show the rest", nodes.len());
        let y = matrix.bottom() - 1;
        let place = Rect::new(matrix.x + 2, y, matrix.width.saturating_sub(4), 1);
        frame.render_widget(
            Paragraph::new(span(text, MUTED)).alignment(Alignment::Right),
            place,
        );
    }
}

fn link_cell(app: &App, from: &str, to: &str) -> Vec<Line<'static>> {
    let measured = app.measuring.as_ref().and_then(|m| m.link.as_ref());
    if measured.is_some_and(|(a, b)| a == from && b == to) {
        return vec![Line::from(vec![
            strong(format!(" {}", spinner()), ACCENT),
            span("measuring", ACCENT),
        ])];
    }
    let Some(record) = app.links.get(&(from.to_string(), to.to_string())) else {
        return vec![Line::from(span(" ·", FAINT))];
    };
    if record.link.error.is_some() {
        return vec![Line::from(strong(" failed", BAD))];
    }
    let mut lines = Vec::new();
    if let Some(ping) = &record.link.ping {
        let us = ping.rtt_us_median;
        lines.push(Line::from(strong(
            format!(" {}", format::latency(us)),
            latency(us),
        )));
    }
    if let Some(probe) = &record.link.probe {
        lines.push(Line::from(span(
            format!(" {}", format::rate(probe.mbit_s)),
            TEXT,
        )));
    }
    lines
}

fn draw_link_detail(frame: &mut Frame, app: &App, area: Rect) {
    let Some((from, to)) = views::selected_link(app) else {
        frame.render_widget(panel(title("Link")), area);
        return;
    };
    let rtts = app
        .links
        .get(&(from, to))
        .map(|record| record.rtts.clone())
        .unwrap_or_default();
    if rtts.len() < 2 || area.height < 14 {
        draw_detail(frame, app, area);
        return;
    }
    let [detail, chart] = Layout::vertical([Constraint::Min(1), Constraint::Length(5)]).areas(area);
    draw_detail(frame, app, detail);
    let block = panel(title("Round trip at each measure"));
    let inner = block.inner(chart).inner(Margin::new(1, 0));
    frame.render_widget(block, chart);
    draw_sparkline(frame, inner, rtts.iter().map(|us| *us as u64), ACCENT);
}

// ---- the console

/// A line of indented JSON, with its colours.
fn json_line(text: &str) -> Line<'static> {
    let indent = text.len() - text.trim_start().len();
    let (space, rest) = text.split_at(indent);
    let mut spans = vec![Span::raw(space.to_string())];
    let value = match rest.split_once("\": ") {
        Some((key, value)) if rest.starts_with('"') => {
            spans.push(span(&key[1..], ACCENT));
            spans.push(span(": ", FAINT));
            value
        }
        _ => rest,
    };
    let color = match value.chars().next() {
        Some('"') => GOOD,
        Some('0'..='9' | '-') => WARN,
        Some('t' | 'f' | 'n') => HOT,
        _ => MUTED,
    };
    spans.push(span(value, color));
    Line::from(spans)
}

fn draw_console(frame: &mut Frame, app: &mut App, area: Rect) {
    let [output, prompt] =
        Layout::vertical([Constraint::Min(1), Constraint::Length(4)]).areas(area);
    let block = panel(title("Console"));
    let inner = block.inner(output).inner(Margin::new(1, 0));
    frame.render_widget(block, output);

    let mut lines: Vec<Line> = Vec::new();
    for exchange in &app.console.exchanges {
        lines.push(Line::from(vec![
            strong("› ", ACCENT),
            strong(&exchange.asked, BRIGHT),
        ]));
        match &exchange.reply {
            None => lines.push(Line::from(span("waiting for the reply…", MUTED))),
            Some((text, true)) => lines.extend(text.lines().map(json_line)),
            Some((text, false)) => {
                lines.extend(text.lines().map(|line| Line::from(span(line, BAD))))
            }
        }
        lines.push(Line::default());
    }
    if lines.is_empty() {
        lines = [
            "Send any request to any server:",
            "",
            "  <server> <request> [arguments]",
            "",
            "  INFO  PEERS  CLIENTS  HISTORY  WAITERS  CONFIG",
            "  FILES [path]           the files under a path",
            "  PING <server> [n]      the latency to another server",
            "  PROBE <server> [bytes] the bandwidth to another server",
            "  COMMIT <path>          mark a file as complete",
            "  RELEASE <id>           answer a blocked app now (ids: WAITERS)",
            "",
            "Tab completes servers, requests and what they take. \"clear\" empties the console.",
        ]
        .map(|line| Line::from(span(line, MUTED)))
        .to_vec();
    }
    let lines = wrap_all(&lines, inner.width as usize);
    let height = inner.height as usize;
    app.console.scroll = app.console.scroll.min(lines.len().saturating_sub(height));
    let first = lines.len().saturating_sub(height + app.console.scroll);
    let total = lines.len();
    let shown: Vec<Line> = lines.into_iter().skip(first).take(height).collect();
    frame.render_widget(Paragraph::new(shown), inner);
    let edge = Rect::new(inner.x, inner.y, inner.width + 1, inner.height);
    draw_scrollbar(frame, edge, first, height, total);

    let typing = app.input == Input::Console;
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(fg(if typing { ACCENT } else { BORDER }))
        .style(base());
    let inner = block.inner(prompt).inner(Margin::new(1, 0));
    frame.render_widget(block, prompt);
    let [line, below] =
        Layout::vertical([Constraint::Length(1), Constraint::Length(1)]).areas(inner);
    let (before, after) = app.console.line.split();
    let mark = Line::from(vec![
        strong("› ", if typing { ACCENT } else { FAINT }),
        span(before.clone(), BRIGHT),
        span(after, BRIGHT),
    ]);
    frame.render_widget(mark, line);
    if !typing {
        frame.render_widget(span("i or Enter to type", FAINT), below);
        return;
    }
    let x = line.x + 2 + Span::raw(before).width() as u16;
    frame.set_cursor_position(Position::new(x.min(line.right().saturating_sub(1)), line.y));
    let candidates = app.candidates();
    let mut hint = candidates
        .iter()
        .take(12)
        .cloned()
        .collect::<Vec<_>>()
        .join("  ");
    if candidates.len() > 12 {
        hint.push_str("  …");
    }
    frame.render_widget(
        clip(
            &Line::from(span(hint, MUTED)),
            below.width as usize,
            Clip::End,
        ),
        below,
    );
}

// ---- the windows

fn help_lines() -> Vec<Line<'static>> {
    let sections: [(&str, &[(&str, &str)]); 6] = [
        (
            "Everywhere",
            &[
                ("1-7  Tab  ←→", "go to a view"),
                ("↑↓  PgUp PgDn  Home End", "select (j and k too)"),
                ("Enter", "everything about the selected row"),
                ("/", "keep the rows with these words"),
                ("s  S", "sort by the next column, turn the order around"),
                ("f", "show only the server of the selected row"),
                ("Esc", "undo the marks, the filter, then the server"),
                ("p", "pause: what you look at stays still"),
                ("R", "refresh now"),
                ("m", "measure the latency and bandwidth of every link"),
                (":", "send a request from the console"),
                ("q  Ctrl-C", "quit"),
            ],
        ),
        (
            "Overview",
            &[("g", "the configuration of the server, as it runs")],
        ),
        (
            "Apps",
            &[("h", "every app that connected, or the ones connected now")],
        ),
        (
            "Links",
            &[("↑↓  h j k l", "the next link, or the one beside it")],
        ),
        (
            "Blocked and Files",
            &[
                ("v", "what the file holds, as bytes and as text"),
                ("Space", "mark a row: r and c then act on every marked one"),
                (
                    "r",
                    "release: the server answers the app now, without waiting",
                ),
                (
                    "c",
                    "commit: the file counts as complete, its readers go on",
                ),
            ],
        ),
        (
            "Mouse",
            &[
                ("click", "a view, a row, a link, or a column to sort by it"),
                ("wheel", "scroll"),
                ("Shift and drag", "select text, as without the monitor"),
            ],
        ),
    ];
    let mut lines = Vec::new();
    for (name, keys) in sections {
        if !lines.is_empty() {
            lines.push(Line::default());
        }
        lines.push(Line::from(strong(name, ACCENT)));
        for (key, what) in keys {
            lines.push(Line::from(vec![
                strong(format!("  {key:<25}"), BRIGHT),
                span(*what, TEXT),
            ]));
        }
    }
    lines
}

fn config_lines(result: &Option<Result<Value, String>>) -> Vec<Line<'static>> {
    let values = match result {
        None => return vec![Line::from(span("Asking the server…", MUTED))],
        Some(Err(error)) => return vec![Line::from(span(error, BAD))],
        Some(Ok(Value::Object(values))) => values,
        Some(Ok(other)) => return vec![Line::from(span(other.to_string(), TEXT))],
    };
    let mut lines: Vec<Line> = Vec::new();
    let mut section = String::new();
    for (key, value) in values {
        let (group, name) = key.rsplit_once('.').unwrap_or(("", key));
        if group != section || lines.is_empty() {
            if !lines.is_empty() {
                lines.push(Line::default());
            }
            lines.push(Line::from(strong(group, ACCENT)));
            section = group.to_string();
        }
        let value = match value {
            Value::String(text) if text.is_empty() => span("not set", FAINT),
            Value::String(text) if text == "<hidden>" => span("hidden", MUTED),
            Value::String(text) => span(text, GOOD),
            Value::Bool(true) => span("true", GOOD),
            Value::Bool(false) => span("false", MUTED),
            other => span(other.to_string(), WARN),
        };
        lines.push(Line::from(vec![
            span(format!("  {name:<28} "), TEXT),
            value,
        ]));
    }
    lines
}

/// The window with the content of a file: the bytes on the left, their text on the right.
fn draw_content(frame: &mut Frame, content: &mut Content, area: Rect) {
    // the offset, then for each byte 3 columns and 1 of text, with a gap every 8 bytes, and one
    // more for a wide character at the end of a row
    let columns = |bytes: u16| 10 + bytes * 3 + bytes / 8 + 1 + bytes + 1;
    let room = area.width.saturating_sub(4 + 4); // the margin, the border and its padding
    let bytes = [32, 16, 8].into_iter().find(|b| columns(*b) <= room);
    let bytes = bytes.unwrap_or(4);
    let width = columns(bytes).max(64).min(room) + 4;
    let mut name = title(&clip_path(&content.path, width.saturating_sub(6) as usize));
    name.style = bold(ACCENT);
    let height = area.height.saturating_sub(2);
    let place = centered(area, width, height);
    let block = panel(name).border_style(fg(ACCENT));
    let inner = block.inner(place).inner(Margin::new(1, 0));
    frame.render_widget(Clear, place);
    frame.render_widget(block, place);
    if inner.height < 4 {
        return;
    }
    let [head, body] = Layout::vertical([Constraint::Length(2), Constraint::Min(1)]).areas(inner);
    content.fit(bytes as u64, body.height as u64);

    let mut spans = vec![span(format!("on {}", content.node), TEXT)];
    if let Some(size) = content.size {
        spans.push(span(
            if content.held == "disk" {
                ", on disk"
            } else {
                ", in memory"
            },
            TEXT,
        ));
        spans.push(span(format!("   {}", format::bytes(size as f64)), BRIGHT));
        if size > 0 {
            let (from, to) = (content.top, content.bottom());
            let part = to as f64 / size as f64 * 100.0;
            spans.push(span(format!("   bytes {from} to {to}, {part:.0}%"), MUTED));
        }
    }
    if content.is_reading() {
        spans.push(strong(format!("   {}", spinner()), ACCENT));
        spans.push(span("reading", ACCENT));
    }
    frame.render_widget(
        clip(&Line::from(spans), head.width as usize, Clip::End),
        head,
    );

    if let Some(error) = &content.error {
        let lines = wrap(&Line::from(span(error, BAD)), body.width as usize);
        frame.render_widget(Paragraph::new(lines), body);
        return;
    }
    let Some(size) = content.size else {
        return;
    };
    if size == 0 {
        let why = "The server has none of its bytes yet. An app that writes a file keeps the last \
                   ones to itself, until there are enough of them or it closes the file. R reads \
                   again.";
        let lines = wrap(&Line::from(span(why, MUTED)), body.width as usize);
        frame.render_widget(Paragraph::new(lines), body);
        return;
    }
    let mut lines = Vec::new();
    let mut start = content.top;
    while start < content.bottom() {
        let end = (start + content.width).min(size);
        lines.push(content_line(content, start, end));
        start += content.width;
    }
    let shown = lines.len();
    frame.render_widget(Paragraph::new(lines), body);
    let edge = Rect::new(body.x, body.y, body.width + 1, body.height);
    let row = |offset: u64| (offset / content.width) as usize;
    draw_scrollbar(frame, edge, row(content.top), shown, row(size - 1) + 1);
}

/// The end of a path that does not fit in `width`.
fn clip_path(path: &str, width: usize) -> String {
    let line = clip(&Line::from(path.to_string()), width, Clip::Start);
    line.spans.iter().map(|s| s.content.as_ref()).collect()
}

/// A row of the content of a file: the bytes from `start` to `end`.
fn content_line(content: &Content, start: u64, end: u64) -> Line<'static> {
    let mut spans = vec![span(format!("{start:08x}  "), MUTED)];
    let glyphs = content.glyphs(start, end);
    let color = |glyph: &Glyph| match glyph {
        Glyph::Text(_) | Glyph::Covered | Glyph::Rest => TEXT,
        Glyph::Control(_) => ACCENT,
        Glyph::Binary => HOT,
        Glyph::Missing => FAINT,
    };
    for index in 0..content.width {
        let hex = match (content.byte(start + index), glyphs.get(index as usize)) {
            (Some(Some(0)), _) => span("00 ", FAINT),
            (Some(Some(byte)), Some(glyph)) => span(format!("{byte:02x} "), color(glyph)),
            (Some(None), Some(_)) => span("-- ", FAINT), // the server does not hold it
            _ => Span::raw("   "),
        };
        spans.push(hex);
        if index % 8 == 7 {
            spans.push(Span::raw(" "));
        }
    }
    spans.push(span("│", BORDER));
    for (index, glyph) in glyphs.iter().enumerate() {
        let read = content.byte(start + index as u64).is_some();
        let shown = match glyph {
            Glyph::Text(c) => *c, // a wide one takes the cell of its next byte
            Glyph::Covered if index > 0 => continue,
            Glyph::Covered | Glyph::Rest => ' ',
            Glyph::Control(sign) => *sign,
            Glyph::Binary => '·',
            Glyph::Missing => ' ',
        };
        if read {
            spans.push(span(shown.to_string(), color(glyph)));
        }
    }
    Line::from(spans)
}

fn draw_popup(frame: &mut Frame, app: &mut App, area: Rect) {
    if let Some(Popup::Content(content)) = &mut app.popup {
        return draw_content(frame, content, area);
    }
    let Some(popup) = &app.popup else {
        return;
    };
    let (name, lines) = match popup {
        Popup::Confirm(pending) => return draw_confirm(frame, pending, area),
        Popup::Content(_) => return,
        Popup::Locate(locate) => return draw_locate(frame, app, locate, area),
        Popup::Help => ("Keys".to_string(), help_lines()),
        Popup::Config { node, result } => {
            (format!("Configuration of {node}"), config_lines(result))
        }
        Popup::Detail => views::detail(app).unwrap_or_else(|| {
            let gone = Line::from(span("It is gone: the app left, or the wait ended.", MUTED));
            ("Details".into(), vec![gone])
        }),
    };
    let width = area.width.saturating_sub(4).min(92);
    let lines = wrap_all(&lines, width.saturating_sub(4) as usize);
    let height = (lines.len() as u16 + 2).min(area.height.saturating_sub(2));
    let place = centered(area, width, height);
    let block = panel(title(&name)).border_style(fg(ACCENT));
    let inner = block.inner(place).inner(Margin::new(1, 0));
    frame.render_widget(Clear, place);
    frame.render_widget(block, place);
    let room = inner.height as usize;
    app.popup_scroll = app.popup_scroll.min(lines.len().saturating_sub(room));
    let total = lines.len();
    let shown: Vec<Line> = lines
        .into_iter()
        .skip(app.popup_scroll)
        .take(room)
        .collect();
    frame.render_widget(Paragraph::new(shown), inner);
    let edge = Rect::new(inner.x, inner.y, inner.width + 1, inner.height);
    draw_scrollbar(frame, edge, app.popup_scroll, room, total);
}

/// The part of `line` that fits in `width` with its cursor, and the column of the cursor.
fn visible(line: &LineEdit, width: usize) -> (String, usize) {
    let (mut before, after) = line.split();
    while Span::raw(before.as_str()).width() >= width.max(1) {
        before.remove(0);
    }
    let column = Span::raw(before.as_str()).width();
    let rest = clip(&Line::from(after), width - column, Clip::End);
    let rest: String = rest.spans.iter().map(|s| s.content.as_ref()).collect();
    (before + &rest, column)
}

/// The window that asks where CAPIO is.
fn draw_locate(frame: &mut Frame, app: &App, locate: &Locate, area: Rect) {
    let width = area.width.saturating_sub(4).min(96);
    let room = width.saturating_sub(4) as usize;
    let label = 15;
    let mut lines: Vec<Line> = Vec::new();
    let why = match app.snapshot.unreachable.first() {
        Some(why) => why.clone(),
        None => "No server answers".into(),
    };
    let why = why.replacen("no capio_server", "No capio_server", 1);
    for text in why.lines() {
        lines.extend(wrap(&Line::from(span(text, WARN)), room));
    }
    lines.extend(wrap(
        &Line::from(span(
            "Where is CAPIO? Enter connects where its configuration says, Ctrl-S starts the server on \
             this machine.",
            TEXT,
        )),
        room,
    ));
    lines.push(Line::default());
    let mut cursor = None;
    for (field, name, line) in [
        (Field::Server, "capio_server", &locate.server),
        (Field::Config, "configuration", &locate.config),
    ] {
        let active = locate.field == field;
        let (text, column) = visible(line, room.saturating_sub(label + 1));
        if active {
            cursor = Some((label + column, lines.len()));
        }
        let hint = match field {
            _ if !text.is_empty() => String::new(),
            Field::Server => "/path/to/capio_server".into(),
            Field::Config => "/path/to/capio.yaml".into(),
        };
        let shown = Span::raw(format!("{text}{hint}")).width();
        let blank = " ".repeat(room.saturating_sub(label + shown));
        let background = Style::new().bg(if active { SELECTED_IDLE } else { RAISED });
        lines.push(Line::from(vec![
            strong(
                format!("{name:<label$}"),
                if active { ACCENT } else { MUTED },
            ),
            Span::styled(text, background.fg(BRIGHT)),
            Span::styled(hint, background.fg(MUTED)),
            Span::styled(blank, background),
        ]));
        lines.push(Line::default());
    }
    if !locate.candidates.is_empty() {
        let text = span(locate.candidates.join("  "), MUTED);
        let mut wrapped = wrap(&Line::from(text), room);
        if wrapped.len() > 4 {
            wrapped.truncate(3);
            wrapped.push(Line::from(span("… type more of it", FAINT)));
        }
        lines.extend(wrapped);
    }
    let state = match &locate.result {
        _ if locate.busy => Some(("Working…".to_string(), MUTED)),
        Some(Err(wrong)) => Some((wrong.clone(), BAD)),
        Some(Ok(text)) => Some((text.clone(), ACCENT)),
        None => None,
    };
    if let Some((text, color)) = state {
        for line in text.lines() {
            lines.extend(wrap(&Line::from(span(line, color)), room));
        }
    }
    let place = centered(area, width, lines.len() as u16 + 2);
    let block = panel(title("Find CAPIO")).border_style(fg(ACCENT));
    let inner = block.inner(place).inner(Margin::new(1, 0));
    frame.render_widget(Clear, place);
    frame.render_widget(block, place);
    frame.render_widget(Paragraph::new(lines), inner);
    if let Some((x, y)) = cursor {
        let at = Position::new(inner.x + x as u16, inner.y + y as u16);
        if inner.contains(at) {
            frame.set_cursor_position(at);
        }
    }
}

fn draw_confirm(frame: &mut Frame, pending: &Pending, area: Rect) {
    const SHOWN: usize = 8;
    let width = area.width.saturating_sub(4).min(76);
    let room = width.saturating_sub(4) as usize;
    let mut lines = vec![Line::default()];
    for item in pending.items.iter().take(SHOWN) {
        lines.extend(wrap(&Line::from(span(item, BRIGHT)), room));
    }
    if pending.items.len() > SHOWN {
        let more = format!("and {} more", pending.items.len() - SHOWN);
        lines.push(Line::from(span(more, MUTED)));
    }
    lines.push(Line::default());
    lines.extend(wrap(&Line::from(span(&pending.consequence, TEXT)), room));
    lines.push(Line::default());
    lines.push(Line::from(vec![
        Span::styled(" y ", bold(BG).bg(WARN)),
        span(" or ", TEXT),
        Span::styled(" Enter ", bold(BG).bg(WARN)),
        span(" yes, do it    ", TEXT),
        Span::styled(" n ", bold(BG).bg(MUTED)),
        span(" cancel", TEXT),
    ]));
    let place = centered(area, width, lines.len() as u16 + 2);
    let block =
        panel(Line::from(strong(format!(" {} ", pending.title), WARN))).border_style(fg(WARN));
    let inner = block.inner(place).inner(Margin::new(1, 0));
    frame.render_widget(Clear, place);
    frame.render_widget(block, place);
    frame.render_widget(Paragraph::new(lines), inner);
}

#[cfg(test)]
mod tests {
    use crate::poller::Command;
    use std::time::Duration;

    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::crossterm::event::{
        KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
    };

    use super::*;
    use crate::app::tests::{app_with, world};
    use crate::poller::Update;

    fn screen(app: &mut App, width: u16, height: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| draw(frame, app)).unwrap();
        let buffer = terminal.backend().buffer();
        buffer
            .content
            .chunks(width.max(1) as usize)
            .map(|row| row.iter().map(|cell| cell.symbol()).collect::<String>() + "\n")
            .collect()
    }

    #[test]
    fn every_view_says_what_it_is_for() {
        let mut app = app_with(world());
        for (tab, words) in [
            (
                Tab::Overview,
                vec!["Servers 2", "Map", "Activity", "backend"],
            ),
            (
                Tab::Apps,
                vec!["Apps connected now 3", "PyCAPIO", "blocked"],
            ),
            (Tab::Files, vec!["Files 2", "/data/", "being written"]),
            (Tab::Blocked, vec!["Blocked apps 2", "Deadlock", "release"]),
            (Tab::Links, vec!["Links between", "Not measured yet"]),
            (Tab::Events, vec!["Nothing happened"]),
            (Tab::Console, vec!["RELEASE <id>"]),
        ] {
            app.show(tab);
            let screen = screen(&mut app, 170, 40);
            for word in words {
                assert!(screen.contains(word), "{tab:?} lacks {word:?}:\n{screen}");
            }
        }
    }

    #[test]
    fn the_details_of_a_server_list_its_apps() {
        let mut app = app_with(world());
        app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        let screen = screen(&mut app, 120, 40);
        assert!(
            screen.contains("reader") && screen.contains("idle"),
            "{screen}"
        );
    }

    #[test]
    fn without_a_server_it_says_how_to_start_one() {
        let mut app = App::new(vec!["unix:/x".into()], Duration::from_secs(2), 0);
        assert!(screen(&mut app, 100, 30).contains("Connecting"));
        let snapshot = crate::monitor::Snapshot {
            taken: Some(std::time::SystemTime::now()),
            unreachable: vec!["unix:/x: refused".into()],
            ..Default::default()
        };
        app.update(Update::Snapshot(Box::new(snapshot)));
        let screen = screen(&mut app, 100, 30);
        assert!(screen.contains("unix:/x: refused"));
        assert!(screen.contains("capio.control.enabled=true"));
        assert!(!screen.contains("live"));
    }

    #[test]
    fn long_lines_wrap_between_words_and_lose_nothing() {
        let text = "one two three /a/very/long/path/without/any/space/in/it end";
        for width in 1..70 {
            let lines = wrap(&Line::from(text), width);
            assert!(lines.iter().all(|line| line.width() <= width));
            let joined: String = lines
                .iter()
                .flat_map(|line| line.spans.iter().map(|s| s.content.as_ref()))
                .collect();
            assert_eq!(joined.replace(' ', ""), text.replace(' ', ""), "{width}");
        }
        assert_eq!(wrap(&Line::from("日本語"), 1).len(), 3); // too narrow for any: it still ends
    }

    #[test]
    fn a_server_without_its_control_service_says_how_to_turn_it_on() {
        let mut snapshot = world();
        let server = &mut snapshot.servers[0];
        server.info = None;
        server.error = Some("INFO: a: the control service is not enabled on this server".into());
        let mut app = app_with(snapshot);
        let screen = screen(&mut app, 120, 30);
        assert!(screen.contains("control off"), "{screen}");
        assert!(screen.contains("-o capio.control.enabled=true"), "{screen}");
    }

    #[test]
    fn a_file_shows_as_bytes_and_text_side_by_side() {
        let mut app = app_with(world());
        app.show(Tab::Files);
        app.key(KeyEvent::new(KeyCode::Char('v'), KeyModifiers::NONE));
        assert!(screen(&mut app, 120, 20).contains("/data/"));
        let data = "città,日本\n".repeat(400);
        let mut reads = 0;
        while let Some(Command::Run(runs)) = app.missing_content() {
            let run = runs.into_iter().next().unwrap();
            let reply = crate::content::tests::read(data.as_bytes(), 0..0, &run.args);
            app.update(Update::Reply {
                run,
                result: Ok(reply),
            });
            reads += 1;
        }
        assert_eq!(reads, 1);
        let wide = screen(&mut app, 200, 20);
        assert!(wide.contains("63 69 74 74 c3 a0 2c e6"), "{wide}");
        assert!(wide.contains("│città ,日"), "{wide}");
        for (width, height) in [(40, 10), (60, 12), (80, 24), (200, 60)] {
            screen(&mut app, width, height);
            app.key(KeyEvent::new(KeyCode::End, KeyModifiers::NONE));
            screen(&mut app, width, height);
        }
        app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(app.popup.is_none());
    }

    #[test]
    fn a_measure_shows_while_it_goes_on() {
        let mut app = app_with(world());
        app.measuring = None; // the one that starts by itself
        app.show(Tab::Links);
        assert!(
            app.key(KeyEvent::new(KeyCode::Char('m'), KeyModifiers::NONE))
                .is_some()
        );
        let update = |done, next: Option<(&str, &str)>| Update::Measuring {
            done,
            total: 2,
            link: None,
            next: next.map(|(from, to)| (from.into(), to.into())),
        };
        app.update(update(1, Some(("b", "a"))));
        let going = screen(&mut app, 120, 30);
        assert!(going.contains("Measuring the links") && going.contains("1 of 2"));
        assert!(
            going.contains("b → a") && going.contains(" measuring"),
            "{going}"
        );
        app.update(update(2, None));
        assert!(screen(&mut app, 120, 30).contains("Measured 2 links"));
    }

    #[test]
    fn the_window_that_asks_fits_any_size() {
        let mut app = App::new(Vec::new(), Duration::from_secs(2), 0);
        app.key(KeyEvent::new(KeyCode::Char('o'), KeyModifiers::NONE));
        for c in "/a/long/path/日本語/that/does/not/fit/in/a/narrow/window".chars() {
            app.key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
        }
        for (width, height) in [(1, 1), (40, 10), (41, 11), (80, 24), (200, 60)] {
            screen(&mut app, width, height);
        }
        let screen = screen(&mut app, 80, 24);
        assert!(screen.contains("Find CAPIO") && screen.contains("window"));
    }

    /// Random keys, clicks, refreshes and sizes: nothing panics, whatever the order.
    #[test]
    fn no_input_breaks_the_interface() {
        let codes = [
            KeyCode::Up,
            KeyCode::Down,
            KeyCode::Left,
            KeyCode::Right,
            KeyCode::PageUp,
            KeyCode::PageDown,
            KeyCode::Home,
            KeyCode::End,
            KeyCode::Enter,
            KeyCode::Esc,
            KeyCode::Tab,
            KeyCode::BackTab,
            KeyCode::Backspace,
            KeyCode::Delete,
        ];
        let letters: Vec<char> = "1234567/:?sSfghmprcRyni jk/aé".chars().collect();
        let mut seed = 42_u64;
        let mut random = |below: usize| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) as usize % below
        };
        for _ in 0..40 {
            let mut app = app_with(world());
            let (mut width, mut height) = (100, 30);
            for _ in 0..150 {
                match random(12) {
                    0 => {
                        let mut next = world();
                        next.servers.truncate(random(3));
                        for server in &mut next.servers {
                            server.clients.truncate(random(3));
                            server.waiters.truncate(random(2));
                            if random(4) == 0 {
                                server.info = None;
                            }
                        }
                        app.update(Update::Snapshot(Box::new(next)));
                    }
                    1 => (width, height) = (random(200) as u16 + 1, random(60) as u16 + 1),
                    2 | 3 => app.mouse(MouseEvent {
                        kind: [
                            MouseEventKind::Down(MouseButton::Left),
                            MouseEventKind::ScrollDown,
                            MouseEventKind::ScrollUp,
                        ][random(3)],
                        column: random(200) as u16,
                        row: random(60) as u16,
                        modifiers: KeyModifiers::NONE,
                    }),
                    4..=7 => {
                        let code = codes[random(codes.len())];
                        app.key(KeyEvent::new(code, KeyModifiers::NONE));
                    }
                    _ => {
                        let code = KeyCode::Char(letters[random(letters.len())]);
                        app.key(KeyEvent::new(code, KeyModifiers::NONE));
                    }
                }
                screen(&mut app, width, height);
            }
        }
    }
}
