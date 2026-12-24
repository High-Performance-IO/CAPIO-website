//! The replies of the console: JSON as tables and rows, or as indented text.

use eframe::egui::{self, RichText, Ui};
use serde_json::{Map, Value};

use super::fmt::{bytes, clean, clock, duration, latency, parse_time, path, quiet, rate};

/// The rows of a table that show.
const ROWS: usize = 100;
/// The characters of the raw JSON that show.
const TEXT: usize = 200_000;
/// The columns that tell the rows apart.
const FIRST: [&str; 6] = ["node", "HostName", "id", "name", "app", "path"];

/// JSON that a server sends as text is JSON all the same.
fn parsed(data: &Value) -> Value {
    if let Value::String(text) = data
        && (text.trim_start().starts_with('{') || text.trim_start().starts_with('['))
        && let Ok(value) = serde_json::from_str(text)
    {
        return value;
    }
    data.clone()
}

/// Whether the JSON shows more than its data as a table.
pub fn structured(data: &Value) -> bool {
    matches!(parsed(data), Value::Object(_) | Value::Array(_))
}

pub fn show(ui: &mut Ui, id: u64, data: &Value, raw: bool) {
    let data = parsed(data);
    ui.push_id(id, |ui| {
        if raw {
            let text = serde_json::to_string_pretty(&data).unwrap_or_default();
            let cut: String = text.chars().take(TEXT).collect();
            egui::ScrollArea::both().max_height(400.0).show(ui, |ui| {
                ui.label(RichText::new(cut).monospace());
            });
            if text.len() > TEXT {
                ui.label(quiet(format!(
                    "The first {TEXT} characters of {}.",
                    bytes(text.len() as f64)
                )));
            }
        } else {
            value(ui, &data);
        }
    });
}

fn is_empty(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::String(s) => s.is_empty(),
        Value::Array(a) => a.is_empty(),
        Value::Object(o) => o.is_empty(),
        _ => false,
    }
}

fn order(keys: Vec<&String>) -> Vec<&String> {
    let mut out: Vec<&String> = FIRST
        .iter()
        .filter_map(|k| keys.iter().find(|x| x.as_str() == *k).copied())
        .collect();
    out.extend(keys.into_iter().filter(|k| !FIRST.contains(&k.as_str())));
    out
}

/// The unit of a value, from the name that CAPIO and Tailscale give it. The dotted names are options.
fn format(key: &str, value: &Value) -> Option<String> {
    if key.contains('.') {
        return None;
    }
    if let Value::String(text) = value {
        let looks = text.len() > 16 && text.as_bytes()[4] == b'-' && text.as_bytes()[10] == b'T';
        if !looks {
            return None;
        }
        return Some(if text.starts_with("0001-") {
            "never".into()
        } else {
            clock(parse_time(text)?)
        });
    }
    let n = value.as_f64()?;
    if ["size", "stored", "bytes"].contains(&key) || key.ends_with("Bytes") {
        return Some(bytes(n));
    }
    if key.contains("_us_") || key.ends_with("_us") {
        return Some(latency(n));
    }
    if key == "mbit_s" {
        return Some(rate(n));
    }
    if key.ends_with("_ms") {
        return Some(if n > 1e11 {
            clock(n as i64)
        } else {
            format!("{n} ms")
        });
    }
    if key == "seconds" || key.ends_with("_s") {
        return Some(if n < 1.0 {
            format!("{:.0} ms", n * 1000.0)
        } else {
            duration(n)
        });
    }
    None
}

/// The name of a value, without the unit that `format` writes.
fn name(key: &str) -> String {
    match key {
        "mbit_s" => "bandwidth".into(),
        "seconds" => "duration".into(),
        _ if key.contains('.') => key.into(),
        _ => {
            // the first unit, which a word or the end follows
            let unit = ["_us", "_ms", "_s"].iter().find_map(|unit| {
                key.match_indices(unit)
                    .find(|(at, _)| {
                        matches!(key[at + unit.len()..].chars().next(), None | Some('_'))
                    })
                    .map(|(at, _)| (at, unit.len()))
            });
            let text = match unit {
                Some((at, length)) => format!("{}{}", &key[..at], &key[at + length..]),
                None => key.to_string(),
            };
            text.replace('_', " ")
        }
    }
}

fn simple(ui: &mut Ui, key: &str, v: &Value) {
    if is_empty(v) {
        ui.label(quiet("–"));
        return;
    }
    if let Value::Bool(b) = v {
        ui.label(if *b { "yes" } else { "no" });
        return;
    }
    if let Some(text) = format(key, v) {
        ui.label(text).on_hover_text(v.to_string());
        return;
    }
    match v {
        Value::String(s) if key == "path" => drop(path(ui, s)),
        Value::String(s) if s.chars().count() > 300 => {
            let start: String = s.chars().take(80).collect();
            egui::CollapsingHeader::new(format!(
                "{}… ({} characters)",
                clean(&start),
                s.chars().count()
            ))
            .id_salt(ui.next_auto_id())
            .show(ui, |ui| drop(ui.label(clean(s))));
        }
        Value::String(s) => drop(ui.label(clean(s))),
        other => drop(ui.label(other.to_string())),
    }
}

fn cell(ui: &mut Ui, key: &str, v: &Value) {
    match v {
        Value::Array(items)
            if items.len() <= 5 && items.iter().all(|i| !i.is_object() && !i.is_array()) =>
        {
            let texts: Vec<String> = items
                .iter()
                .map(|i| i.as_str().map_or(i.to_string(), clean))
                .collect();
            ui.label(texts.join(", "));
        }
        Value::Array(items) if !items.is_empty() => {
            let title = super::fmt::count(items.len(), "item");
            egui::CollapsingHeader::new(title)
                .id_salt(ui.next_auto_id())
                .show(ui, |ui| value(ui, v));
        }
        Value::Object(fields) if !fields.is_empty() => {
            let title = super::fmt::count(fields.len(), "field");
            egui::CollapsingHeader::new(title)
                .id_salt(ui.next_auto_id())
                .show(ui, |ui| value(ui, v));
        }
        _ => simple(ui, key, v),
    }
}

/// `rows` are pairs of a name, which may be none, and an object.
fn table(ui: &mut Ui, rows: &[(Option<String>, &Map<String, Value>)]) {
    let mut keys: Vec<&String> = Vec::new();
    for (_, row) in rows {
        for (key, v) in row.iter() {
            if !is_empty(v) && !keys.contains(&key) {
                keys.push(key);
            }
        }
    }
    let keys = order(keys);
    let named = rows.iter().any(|(title, _)| title.is_some());
    egui::ScrollArea::horizontal()
        .id_salt(ui.next_auto_id())
        .show(ui, |ui| {
            egui::Grid::new(ui.next_auto_id())
                .striped(true)
                .spacing([14.0, 4.0])
                .show(ui, |ui| {
                    if named {
                        ui.label(quiet("key"));
                    }
                    for key in &keys {
                        ui.label(quiet(name(key))).on_hover_text(key.as_str());
                    }
                    ui.end_row();
                    for (title, row) in rows.iter().take(ROWS) {
                        if named {
                            ui.label(
                                RichText::new(clean(title.as_deref().unwrap_or_default())).strong(),
                            );
                        }
                        for key in &keys {
                            match row.get(key.as_str()) {
                                Some(v) => cell(ui, key, v),
                                None => drop(ui.label(quiet("–"))),
                            }
                        }
                        ui.end_row();
                    }
                });
        });
    if rows.len() > ROWS {
        ui.label(quiet(format!(
            "The first {ROWS} of {} rows. Raw JSON has all of them.",
            rows.len()
        )));
    }
}

fn value(ui: &mut Ui, v: &Value) {
    match v {
        Value::Array(items) if items.is_empty() => drop(ui.label(quiet("Empty list"))),
        Value::Array(items) if items.iter().all(Value::is_object) => {
            let rows: Vec<_> = items
                .iter()
                .filter_map(Value::as_object)
                .map(|o| (None, o))
                .collect();
            table(ui, &rows);
        }
        Value::Array(items) => {
            let wrapped: Vec<Map<String, Value>> = items
                .iter()
                .map(|item| Map::from_iter([("value".to_string(), item.clone())]))
                .collect();
            let rows: Vec<_> = wrapped
                .iter()
                .enumerate()
                .map(|(i, o)| (Some(i.to_string()), o))
                .collect();
            table(ui, &rows);
        }
        Value::Object(fields) if fields.is_empty() => drop(ui.label(quiet("Empty"))),
        Value::Object(fields) => {
            let keys = order(fields.keys().collect());
            // a map of objects alike, such as the peers of a tailnet, is a table
            let objects: Vec<&Map<String, Value>> =
                fields.values().filter_map(Value::as_object).collect();
            if fields.len() > 1
                && objects.len() == fields.len()
                && objects[0]
                    .keys()
                    .any(|k| objects.iter().all(|o| o.contains_key(k)))
            {
                let rows: Vec<_> = keys
                    .iter()
                    .map(|k| {
                        (
                            Some(k.to_string()),
                            fields[k.as_str()].as_object().expect("an object"),
                        )
                    })
                    .collect();
                return table(ui, &rows);
            }
            let nested = |v: &Value| match v {
                Value::Object(o) => !o.is_empty(),
                Value::Array(a) => {
                    !a.is_empty()
                        && (a.len() > 20 || a.iter().any(|i| i.is_object() || i.is_array()))
                }
                _ => false,
            };
            egui::Grid::new(ui.next_auto_id())
                .spacing([14.0, 4.0])
                .show(ui, |ui| {
                    for key in keys.iter().filter(|k| !nested(&fields[k.as_str()])) {
                        ui.label(RichText::new(name(key)).strong())
                            .on_hover_text(key.as_str());
                        let v = &fields[key.as_str()];
                        match v {
                            Value::Array(a) if !a.is_empty() => {
                                let texts: Vec<String> = a
                                    .iter()
                                    .map(|i| i.as_str().map_or(i.to_string(), clean))
                                    .collect();
                                ui.label(texts.join(", "));
                            }
                            _ => simple(ui, key, v),
                        }
                        ui.end_row();
                    }
                });
            for key in keys.iter().filter(|k| nested(&fields[k.as_str()])) {
                let v = &fields[key.as_str()];
                let title = match v {
                    Value::Array(a) => format!("{} ({})", name(key), a.len()),
                    _ => name(key),
                };
                egui::CollapsingHeader::new(RichText::new(title).strong())
                    .id_salt(ui.next_auto_id())
                    .default_open(true)
                    .show(ui, |ui| value(ui, v));
            }
        }
        other => simple(ui, "", other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn values_are_written_with_their_unit() {
        let text = |key: &str, v: Value| format(key, &v);
        assert_eq!(text("size", json!(2048)).as_deref(), Some("2.0 KiB"));
        assert_eq!(text("rtt_us_median", json!(250)).as_deref(), Some("250 µs"));
        assert_eq!(text("uptime_s", json!(90)).as_deref(), Some("1m 30s"));
        assert_eq!(text("capio.cache.size", json!(2048)), None);
        assert_eq!(
            text("LastSeen", json!("0001-01-01T00:00:00Z")).as_deref(),
            Some("never")
        );
        assert_eq!(name("rtt_us_median"), "rtt median");
        assert_eq!(name("uptime_s"), "uptime");
        assert!(structured(&json!("{\"a\": 1}")));
        assert!(!structured(&json!("plain")));
    }
}
