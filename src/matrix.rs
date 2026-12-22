//! The speeds from each server to each other one, as a table: its row is the selected server.

use ratatui::Frame;
use ratatui::layout::{Margin, Rect};
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::widgets::{Block, BorderType, Paragraph};

use crate::app::App;
use crate::format::{self, Clip, clip};
use crate::theme::{
    ACCENT, BAD, BG, BORDER, FAINT, MUTED, RAISED, SELECTED, SELECTED_IDLE, TEXT, base, fg, latency,
};
use crate::ui::{span, spinner, strong};

/// The rows of a cell.
const TALL: u16 = 2;

/// The rows that it needs to show every server; none when there are no links.
pub fn height(app: &App) -> Option<u16> {
    let count = app.live_nodes().len() as u16;
    (count > 1).then(|| count.saturating_mul(TALL).saturating_add(3))
}

/// The first shown of `count`, with room for `room`, so that the one at `at` shows.
fn first(at: usize, room: usize, count: usize) -> usize {
    (at + 1)
        .saturating_sub(room)
        .min(count.saturating_sub(room))
}

/// What was measured from a server to another.
fn cell(app: &App, from: &str, to: &str) -> Vec<Line<'static>> {
    let measured = app.measuring.as_ref().and_then(|m| m.link.as_ref());
    if measured.is_some_and(|(a, b)| a == from && b == to) {
        let text = vec![
            strong(format!(" {}", spinner()), ACCENT),
            span("measuring", ACCENT),
        ];
        return vec![Line::from(text)];
    }
    let Some(record) = app.links.get(&(from.to_string(), to.to_string())) else {
        return vec![Line::from(span(" ·", FAINT))];
    };
    if record.link.error.is_some() {
        return vec![Line::from(strong(" failed", BAD))];
    }
    let trip = record.link.ping.as_ref().map(|ping| ping.rtt_us_median);
    let trip = trip.map(|us| strong(format!(" {}", format::latency(us)), latency(us)));
    let rate = record.link.probe.as_ref().map(|probe| probe.mbit_s);
    let rate = rate.map(|rate| span(format!(" {}", format::rate(rate)), TEXT));
    trip.into_iter().chain(rate).map(Line::from).collect()
}

/// Draw it. The arrows move in it when `App::in_matrix`.
pub fn draw(frame: &mut Frame, app: &mut App, area: Rect) {
    let (rows, columns) = app.matrix_nodes();
    let selected = app.matrix_cell();
    let active = app.in_matrix;
    let mut block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(fg(if active { ACCENT } else { BORDER }))
        .style(base())
        .title(Line::from(vec![
            strong(" Speeds ", TEXT),
            span("from ↓ to → ", MUTED),
        ]));
    let inner = block.inner(area).inner(Margin::new(1, 0));
    let widest = columns.iter().map(|name| Line::from(name.as_str()).width());
    let longest = widest.max().unwrap_or(0) as u16;
    let names = longest.clamp(8, 20) + 1;
    // wide enough for a speed, and for the name above it if it is not long
    let cell_width = (longest + 2).clamp(12, 16);
    // or as wide as lets every server show, if that is enough for a speed
    let each = inner.width.saturating_sub(names) / (columns.len() as u16).max(1);
    let cell_width = each.saturating_sub(1).clamp(12, cell_width);
    let wide = (inner.width.saturating_sub(names) / (cell_width + 1)).max(1) as usize;
    let tall = (inner.height.saturating_sub(1) / TALL).max(1) as usize;
    let place_of = |names: &[String], name: &str| names.iter().position(|other| other == name);
    let row = selected
        .as_ref()
        .and_then(|(from, _)| place_of(&rows, from));
    let column = selected.as_ref().and_then(|(_, to)| place_of(&columns, to));
    let top = first(row.unwrap_or(0), tall, rows.len());
    let left = first(column.unwrap_or(0), wide, columns.len());

    let mut note = Vec::new();
    if tall < rows.len() || wide < columns.len() {
        let range = |first: usize, room: usize, count: usize| {
            format!("{}–{}", first + 1, (first + room).min(count))
        };
        note.push(span(
            format!(
                " from {} to {} of {} ",
                range(top, tall, rows.len()),
                range(left, wide, columns.len()),
                columns.len()
            ),
            MUTED,
        ));
    }
    if active {
        note.extend([strong(" ←→↑↓", ACCENT), span(" move  ", MUTED)]);
        note.extend([strong("Esc", ACCENT), span(" leave ", MUTED)]);
    } else if columns.len() > 1 {
        note.extend([strong(" x", ACCENT), span(" move in it ", MUTED)]);
    }
    block = block.title_bottom(Line::from(note).right_aligned());
    frame.render_widget(block, area);

    if columns.len() < 2 {
        let text = "Speeds need two servers with their control service on";
        frame.render_widget(Paragraph::new(span(text, MUTED)), inner);
        return;
    }
    let name = |name: &str, lit: bool, width: u16| {
        let color = if lit { ACCENT } else { TEXT };
        clip(
            &Line::from(strong(name.to_string(), color)),
            width as usize,
            Clip::End,
        )
    };
    for (index, to) in columns.iter().enumerate().skip(left).take(wide) {
        let x = inner.x + names + (index - left) as u16 * (cell_width + 1);
        let place = Rect::new(x + 1, inner.y, cell_width - 1, 1).intersection(inner);
        frame.render_widget(
            name(to, active && Some(index) == column, cell_width - 1),
            place,
        );
    }
    for (index, from) in rows.iter().enumerate().skip(top).take(tall) {
        let y = inner.y + 1 + (index - top) as u16 * TALL;
        let place = Rect::new(inner.x, y, names - 1, 1).intersection(inner);
        frame.render_widget(name(from, Some(index) == row, names - 1), place);
        for (other, to) in columns.iter().enumerate().skip(left).take(wide) {
            let x = inner.x + names + (other - left) as u16 * (cell_width + 1);
            let place = Rect::new(x, y, cell_width, TALL).intersection(inner);
            let background = match Some(index) == row {
                true if active && Some(other) == column => SELECTED,
                _ if from == to => BG,
                true => SELECTED_IDLE,
                // the rows are told apart without a line between them
                false if index % 2 == 0 => RAISED,
                false => BG,
            };
            let lines = match from == to {
                true => vec![Line::from(span(" —", FAINT))],
                false => cell(app, from, to),
            };
            let text = Paragraph::new(lines).style(Style::new().bg(background));
            frame.render_widget(text, place);
            app.hits.cells.push((place, (from.clone(), to.clone())));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_selected_cell_is_always_among_the_shown_ones() {
        for count in 1..12 {
            for room in 1..14 {
                for at in 0..count {
                    let first = first(at, room, count);
                    assert!(first <= at && at < first + room);
                    assert!(first == 0 || first + room <= count); // no empty place at the end
                }
            }
        }
    }
}
