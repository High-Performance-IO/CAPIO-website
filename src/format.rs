//! Values as people read them, and text cut to a width.

use std::time::{SystemTime, UNIX_EPOCH};

use chrono::{DateTime, Local};
use ratatui::text::{Line, Span};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// A duration: "3.2s", "4m10s", "2h05m", "3d04h".
pub fn duration(seconds: f64) -> String {
    let whole = seconds.max(0.0) as u64;
    if whole < 60 {
        format!("{:.1}s", (seconds.max(0.0) * 10.0).floor() / 10.0)
    } else if whole < 3600 {
        format!("{}m{:02}s", whole / 60, whole % 60)
    } else if whole < 86400 {
        format!("{}h{:02}m", whole / 3600, whole / 60 % 60)
    } else {
        format!("{}d{:02}h", whole / 86400, whole / 3600 % 24)
    }
}

/// Bytes: "512 B", "3.1 MiB".
pub fn bytes(bytes: f64) -> String {
    let mut value = bytes.max(0.0);
    if value < 1024.0 {
        return format!("{value:.0} B");
    }
    for unit in ["KiB", "MiB", "GiB"] {
        value /= 1024.0;
        if value < 1024.0 {
            return format!("{value:.1} {unit}");
        }
    }
    format!("{:.1} TiB", value / 1024.0)
}

/// A round trip in microseconds: "240 µs", "3.2 ms", "38 ms".
pub fn latency(us: f64) -> String {
    if us < 1_000.0 {
        format!("{us:.0} µs")
    } else if us < 10_000.0 {
        format!("{:.1} ms", us / 1_000.0)
    } else {
        format!("{:.0} ms", us / 1_000.0)
    }
}

/// A bandwidth in Mbit/s: "88 Mbit/s", "9.3 Gbit/s".
pub fn rate(mbit_s: f64) -> String {
    if mbit_s < 10.0 {
        format!("{mbit_s:.1} Mbit/s")
    } else if mbit_s < 1_000.0 {
        format!("{mbit_s:.0} Mbit/s")
    } else {
        format!("{:.1} Gbit/s", mbit_s / 1_000.0)
    }
}

/// The bandwidths of the two directions of a link: one when they are about the same.
pub fn rates(mbit_s: &[f64]) -> String {
    let low = mbit_s.iter().copied().fold(f64::MAX, f64::min);
    let high = mbit_s.iter().copied().fold(0.0, f64::max);
    if high <= low * 1.1 {
        return rate(high);
    }
    let (from, to) = (rate(low), rate(high));
    match (from.split_once(' '), to.split_once(' ')) {
        (Some((number, unit)), Some((_, other))) if unit == other => format!("{number}–{to}"),
        _ => format!("{from} – {to}"),
    }
}

/// "1 app", "3 apps".
pub fn count(number: usize, what: &str) -> String {
    format!("{number} {what}{}", if number == 1 { "" } else { "s" })
}

/// The local time of day.
pub fn clock(time: SystemTime) -> String {
    DateTime::<Local>::from(time).format("%H:%M:%S").to_string()
}

/// The local time of a number of milliseconds since the epoch, with the day if it is not today.
pub fn clock_ms(ms: i64) -> String {
    let Some(time) = DateTime::from_timestamp_millis(ms) else {
        return String::new();
    };
    let time = time.with_timezone(&Local);
    if time.date_naive() == Local::now().date_naive() {
        time.format("%H:%M:%S").to_string()
    } else {
        time.format("%d %b %H:%M").to_string()
    }
}

/// Now, in milliseconds since the epoch.
pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

/// Which end of a text that does not fit is cut.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Clip {
    #[default]
    End,
    /// For paths: the end tells them apart.
    Start,
}

/// `line` in at most `width` columns, with "…" where it is cut.
pub fn clip(line: &Line<'static>, width: usize, clip: Clip) -> Line<'static> {
    if line.width() <= width {
        return line.clone();
    }
    if width == 0 {
        return Line::default();
    }
    let mut left = width - 1;
    let mut spans: Vec<Span<'static>> = Vec::new();
    let keep = |text: &str, left: &mut usize| -> String {
        let mut kept = String::new();
        let mut take = |c: char| {
            let columns = c.width().unwrap_or(0);
            let fits = columns <= *left;
            if fits {
                *left -= columns;
                kept.push(c);
            } else {
                *left = 0;
            }
            fits
        };
        match clip {
            Clip::End => text.chars().all(&mut take),
            Clip::Start => text.chars().rev().all(&mut take),
        };
        match clip {
            Clip::End => kept,
            Clip::Start => kept.chars().rev().collect(),
        }
    };
    let ordered: Box<dyn Iterator<Item = &Span<'static>>> = match clip {
        Clip::End => Box::new(line.spans.iter()),
        Clip::Start => Box::new(line.spans.iter().rev()),
    };
    let mut last = line.style;
    for span in ordered {
        last = span.style;
        let whole = span.content.width() <= left;
        let text = keep(&span.content, &mut left);
        if !text.is_empty() {
            spans.push(Span::styled(text, span.style));
        }
        if !whole {
            break;
        }
    }
    spans.push(Span::styled("…", last));
    if clip == Clip::Start {
        spans.reverse();
    }
    Line::from(spans).style(line.style)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_two_directions_of_a_link_make_one_text() {
        assert_eq!(rates(&[84.0]), rate(84.0));
        assert_eq!(rates(&[84.0, 80.0]), rate(84.0));
        assert_eq!(rates(&[84.0, 42.0]), format!("42–{}", rate(84.0)));
        assert!(rates(&[84.0, 9_300.0]).contains(" – "));
    }

    #[test]
    fn values_are_short_and_have_units() {
        assert_eq!(duration(3.25), "3.2s");
        assert_eq!(duration(59.99), "59.9s");
        assert_eq!(duration(250.0), "4m10s");
        assert_eq!(duration(7500.0), "2h05m");
        assert_eq!(duration(100_000.0), "1d03h");
        assert_eq!(bytes(512.0), "512 B");
        assert_eq!(bytes(3.1 * 1024.0 * 1024.0), "3.1 MiB");
        assert_eq!(latency(240.4), "240 µs");
        assert_eq!(latency(3_210.0), "3.2 ms");
        assert_eq!(latency(38_400.0), "38 ms");
        assert_eq!(rate(88.2), "88 Mbit/s");
        assert_eq!(rate(9_300.0), "9.3 Gbit/s");
        assert_eq!(count(1, "app"), "1 app");
        assert_eq!(count(0, "app"), "0 apps");
    }

    #[test]
    fn a_path_keeps_its_end_and_a_name_its_start() {
        let line = Line::from(vec![Span::raw("/data/run/"), Span::raw("part-1")]);
        let text = |line: Line| {
            line.spans
                .iter()
                .map(|s| s.content.as_ref())
                .collect::<String>()
        };
        assert_eq!(text(clip(&line, 40, Clip::Start)), "/data/run/part-1");
        assert_eq!(text(clip(&line, 9, Clip::Start)), "…n/part-1");
        assert_eq!(text(clip(&line, 4, Clip::Start)), "…t-1");
        assert_eq!(text(clip(&line, 7, Clip::End)), "/data/…");
        assert_eq!(text(clip(&line, 12, Clip::End)), "/data/run/p…");
        assert_eq!(text(clip(&line, 0, Clip::End)), "");
        // a wide character is never cut in two
        assert_eq!(text(clip(&Line::from("日本語"), 4, Clip::End)), "日…");
    }
}
