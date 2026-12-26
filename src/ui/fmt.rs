//! How values read in the window, the colours that tell how things are, and the small pieces that
//! every view uses.

use std::cmp::Ordering;

use chrono::{Local, TimeZone};
use eframe::egui::{self, Color32, RichText, Ui};
use serde_json::Value;

// ---- values

/// "45s", "4m 10s", "2h 05m", "3d 04h".
pub fn duration(seconds: f64) -> String {
    let whole = seconds.max(0.0).floor() as u64;
    if whole < 60 {
        format!("{whole}s")
    } else if whole < 3600 {
        format!("{}m {:02}s", whole / 60, whole % 60)
    } else if whole < 86400 {
        format!("{}h {:02}m", whole / 3600, whole / 60 % 60)
    } else {
        format!("{}d {:02}h", whole / 86400, whole / 3600 % 24)
    }
}

pub fn bytes(count: f64) -> String {
    let mut value = count.max(0.0);
    if value < 1024.0 {
        return format!("{} B", value.round());
    }
    for unit in ["KiB", "MiB", "GiB", "TiB"] {
        value /= 1024.0;
        if value < 1024.0 || unit == "TiB" {
            return format!("{value:.1} {unit}");
        }
    }
    unreachable!()
}

pub fn latency(us: f64) -> String {
    if us < 1000.0 {
        format!("{us:.0} µs")
    } else if us < 10000.0 {
        format!("{:.1} ms", us / 1000.0)
    } else {
        format!("{:.0} ms", us / 1000.0)
    }
}

pub fn rate(mbit: f64) -> String {
    if mbit < 10.0 {
        format!("{mbit:.1} Mbit/s")
    } else if mbit < 1000.0 {
        format!("{mbit:.0} Mbit/s")
    } else {
        format!("{:.1} Gbit/s", mbit / 1000.0)
    }
}

pub fn count(number: usize, what: &str) -> String {
    crate::format::count(number, what)
}

/// A number with a comma between the thousands.
pub fn thousands(number: u64) -> String {
    let text = number.to_string();
    let mut out = String::new();
    for (i, c) in text.chars().enumerate() {
        if i > 0 && (text.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// The local time of `ms`, with the day if it is not today.
pub fn clock(ms: i64) -> String {
    let Some(time) = Local.timestamp_millis_opt(ms).single() else {
        return "–".into();
    };
    let hours = time.format("%H:%M:%S").to_string();
    if time.date_naive() == Local::now().date_naive() {
        hours
    } else {
        format!("{} {hours}", time.format("%-d %b"))
    }
}

/// The milliseconds since the epoch of an RFC 3339 time; none for the zero time of Go.
pub fn parse_time(text: &str) -> Option<i64> {
    if text.is_empty() || text.starts_with("0001-") {
        return None;
    }
    chrono::DateTime::parse_from_rfc3339(text)
        .ok()
        .map(|time| time.timestamp_millis())
}

/// The characters that have no shape, or that turn the text around them, as a sign: the names come
/// from the servers.
pub fn clean(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '\u{0}'..='\u{8}' | '\u{b}'..='\u{1f}' | '\u{7f}'..='\u{9f}' => '\u{fffd}',
            '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => {
                '\u{fffd}'
            }
            c => c,
        })
        .collect()
}

/// Two texts in the order people expect: the numbers in them by their value.
pub fn natural(a: &str, b: &str) -> Ordering {
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(p), Some(q)) if p.is_ascii_digit() && q.is_ascii_digit() => {
                let number = |it: &mut std::iter::Peekable<std::str::Chars>| {
                    let mut digits = String::new();
                    while let Some(c) = it.peek().filter(|c| c.is_ascii_digit()) {
                        digits.push(*c);
                        it.next();
                    }
                    digits.trim_start_matches('0').to_string()
                };
                let (m, n) = (number(&mut x), number(&mut y));
                match m.len().cmp(&n.len()).then_with(|| m.cmp(&n)) {
                    Ordering::Equal => {}
                    other => return other,
                }
            }
            (Some(p), Some(q)) => match p.to_lowercase().cmp(q.to_lowercase()).then(p.cmp(&q)) {
                Ordering::Equal => {
                    x.next();
                    y.next();
                }
                other => return other,
            },
        }
    }
}

// ---- JSON

/// What the views read of the sections, which are JSON.
pub trait Json {
    fn s(&self, key: &str) -> &str;
    fn i(&self, key: &str) -> i64;
    fn f(&self, key: &str) -> f64;
    fn b(&self, key: &str) -> bool;
    fn list(&self, key: &str) -> &[Value];
    fn has(&self, key: &str) -> bool;
}

impl Json for Value {
    fn s(&self, key: &str) -> &str {
        self[key].as_str().unwrap_or_default()
    }
    fn i(&self, key: &str) -> i64 {
        self[key].as_i64().unwrap_or_default()
    }
    fn f(&self, key: &str) -> f64 {
        self[key].as_f64().unwrap_or_default()
    }
    fn b(&self, key: &str) -> bool {
        self[key].as_bool().unwrap_or_default()
    }
    fn list(&self, key: &str) -> &[Value] {
        self[key].as_array().map(Vec::as_slice).unwrap_or_default()
    }
    fn has(&self, key: &str) -> bool {
        !self[key].is_null()
    }
}

pub fn strings(values: &[Value]) -> Vec<&str> {
    values.iter().filter_map(Value::as_str).collect()
}

// ---- colours

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Good,
    Warn,
    Bad,
    Off,
    Plain,
}

pub fn tone(ui: &Ui, tone: Tone) -> Color32 {
    let dark = ui.visuals().dark_mode;
    match (tone, dark) {
        (Tone::Good, false) => Color32::from_rgb(0x1a, 0x7f, 0x37),
        (Tone::Good, true) => Color32::from_rgb(0x4a, 0xc2, 0x6b),
        (Tone::Warn, false) => Color32::from_rgb(0x9a, 0x67, 0x00),
        (Tone::Warn, true) => Color32::from_rgb(0xe3, 0xb3, 0x41),
        (Tone::Bad, false) => Color32::from_rgb(0xc0, 0x1c, 0x28),
        (Tone::Bad, true) => Color32::from_rgb(0xf8, 0x71, 0x6c),
        (Tone::Off, _) => ui.visuals().weak_text_color(),
        (Tone::Plain, _) => ui.visuals().text_color(),
    }
}

/// The colours of the lines of a chart, in the order that tells them apart best.
pub const SERIES: [&str; 8] = [
    "one", "two", "three", "yellow", "magenta", "green", "four", "red",
];

pub fn series(dark: bool, name: &str) -> Color32 {
    let (light, night) = match name {
        "one" => ((0x25, 0x63, 0xeb), (0x60, 0xa5, 0xfa)),
        "two" => ((0xea, 0x58, 0x0c), (0xfb, 0x92, 0x3c)),
        "three" => ((0x0d, 0x94, 0x88), (0x2d, 0xd4, 0xbf)),
        "yellow" => ((0xca, 0x8a, 0x04), (0xfa, 0xcc, 0x15)),
        "magenta" => ((0xc0, 0x26, 0xd3), (0xe8, 0x79, 0xf9)),
        "green" => ((0x16, 0xa3, 0x4a), (0x4a, 0xde, 0x80)),
        "four" => ((0x7c, 0x3a, 0xed), (0xa7, 0x8b, 0xfa)),
        _ => ((0xdc, 0x26, 0x26), (0xf8, 0x71, 0x71)),
    };
    let (r, g, b) = if dark { night } else { light };
    Color32::from_rgb(r, g, b)
}

pub fn accent(ui: &Ui) -> Color32 {
    super::style::of(ui).accent
}

/// The background of a notice of `tone`.
pub fn soft(ui: &Ui, of: Tone) -> Color32 {
    let base = tone(ui, of);
    let alpha = if ui.visuals().dark_mode { 40 } else { 28 };
    Color32::from_rgba_unmultiplied(base.r(), base.g(), base.b(), alpha)
}

// ---- pieces

pub fn quiet(text: impl Into<String>) -> RichText {
    RichText::new(text.into()).weak()
}

/// A sign and a word in the colour of how something is, as a pill.
pub fn badge(ui: &mut Ui, (icon, word, of): (&str, &str, Tone), more: Option<String>) {
    let color = tone(ui, of);
    let fill = match of {
        Tone::Off | Tone::Plain => ui.visuals().widgets.inactive.weak_bg_fill,
        _ => soft(ui, of),
    };
    egui::Frame::new()
        .fill(fill)
        .corner_radius(9)
        .inner_margin(egui::Margin::symmetric(8, 2))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.horizontal(|ui| {
                ui.label(RichText::new(icon).color(color).small());
                ui.label(RichText::new(word).color(color).small());
                if let Some(more) = more {
                    ui.label(
                        RichText::new(more)
                            .color(ui.visuals().weak_text_color())
                            .small(),
                    );
                }
            });
        });
}

/// A path, with its last part stronger: that is what tells two of them apart.
pub fn path(ui: &mut Ui, text: &str) -> egui::Response {
    let text = clean(text);
    let cut = text.trim_end_matches('/').rfind('/').map_or(0, |at| at + 1);
    let mut job = egui::text::LayoutJob::default();
    let style = ui.style();
    let font = egui::TextStyle::Body.resolve(style);
    let weak = ui.visuals().weak_text_color();
    let strong = ui.visuals().strong_text_color();
    job.append(
        &text[..cut],
        0.0,
        egui::TextFormat::simple(font.clone(), weak),
    );
    job.append(&text[cut..], 0.0, egui::TextFormat::simple(font, strong));
    ui.label(job).on_hover_text(text)
}

/// A notice of `tone` across the width: a line of its colour at its left.
pub fn notice(ui: &mut Ui, of: Tone, text: &str) {
    let bar = match of {
        Tone::Plain | Tone::Off => super::style::of(ui).accent,
        _ => tone(ui, of),
    };
    let fill = match of {
        Tone::Plain | Tone::Off => super::style::of(ui).chosen,
        _ => soft(ui, of),
    };
    let response = egui::Frame::new()
        .fill(fill)
        .corner_radius(6)
        .inner_margin(egui::Margin {
            left: 14,
            right: 12,
            top: 8,
            bottom: 8,
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(clean(text)).color(ui.visuals().strong_text_color()));
        })
        .response;
    let r = response.rect;
    let left = egui::Rect::from_min_max(r.left_top(), egui::pos2(r.left() + 3.0, r.bottom()));
    ui.painter().rect_filled(
        left,
        egui::CornerRadius {
            nw: 6,
            sw: 6,
            ne: 0,
            se: 0,
        },
        bar,
    );
    ui.add_space(4.0);
}

/// A box with a title and tools at its right.
pub fn panel<R>(
    ui: &mut Ui,
    title: &str,
    tools: impl FnOnce(&mut Ui),
    body: impl FnOnce(&mut Ui) -> R,
) -> R {
    panel_with(ui, title, &mut (), |ui, _| tools(ui), |ui, _| body(ui))
}

/// A panel whose tools and body change the same `it`.
pub fn panel_with<C: ?Sized, R>(
    ui: &mut Ui,
    title: &str,
    it: &mut C,
    tools: impl FnOnce(&mut Ui, &mut C),
    body: impl FnOnce(&mut Ui, &mut C) -> R,
) -> R {
    let inner = super::style::card(ui)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.set_min_height(24.0);
                let strong = ui.visuals().strong_text_color();
                ui.label(
                    RichText::new(title)
                        .font(super::style::title(14.5))
                        .color(strong),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    tools(ui, it)
                });
            });
            ui.add_space(8.0);
            body(ui, it)
        })
        .inner;
    ui.add_space(12.0);
    inner
}

/// A row of a list of names and values.
pub fn field(ui: &mut Ui, name: &str, value: impl FnOnce(&mut Ui)) {
    ui.label(quiet(name));
    ui.horizontal_wrapped(|ui| value(ui));
    ui.end_row();
}

/// A button that does what it says, in red.
pub fn danger(text: &str) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text.to_string()).color(Color32::WHITE))
        .fill(Color32::from_rgb(0xd1, 0x34, 0x38))
        .corner_radius(6)
}

/// The button of the main action of a place.
pub fn main_button(ui: &Ui, text: &str) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text.to_string()).color(Color32::WHITE))
        .fill(super::style::of(ui).accent)
        .corner_radius(6)
}

/// The space between two parts of a form, and between a label and its field.
pub const FORM_GAP: f32 = 18.0;
pub const LABEL_GAP: f32 = 4.0;

/// The label of a field of a form, with its space under it.
pub fn form_label(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).strong());
    ui.add_space(LABEL_GAP);
}

/// What a field means, small, under the field.
pub fn form_hint(ui: &mut Ui, text: &str) {
    ui.add_space(2.0);
    ui.label(quiet(text).small());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_read_as_on_the_page() {
        assert_eq!(duration(45.9), "45s");
        assert_eq!(duration(250.0), "4m 10s");
        assert_eq!(duration(7500.0), "2h 05m");
        assert_eq!(bytes(512.0), "512 B");
        assert_eq!(bytes(1536.0), "1.5 KiB");
        assert_eq!(latency(266.0), "266 µs");
        assert_eq!(latency(1500.0), "1.5 ms");
        assert_eq!(rate(9600.0), "9.6 Gbit/s");
        assert_eq!(thousands(8467), "8,467");
        assert_eq!(thousands(12), "12");
        assert_eq!(clean("a\u{202e}b"), "a\u{fffd}b");
    }

    #[test]
    fn names_with_numbers_are_in_order() {
        let mut names = vec!["node-10", "node-9", "Node-1", "alpha"];
        names.sort_by(|a, b| natural(a, b));
        assert_eq!(names, ["alpha", "Node-1", "node-9", "node-10"]);
        assert_eq!(parse_time("0001-01-01T00:00:00Z"), None);
        assert_eq!(parse_time("1970-01-01T00:00:01Z"), Some(1000));
    }
}
