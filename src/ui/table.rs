//! A table of rows of JSON: its columns sort it, and a long one shows a page at a time.

use std::cmp::Ordering;
use std::collections::HashSet;

use eframe::egui::{self, RichText, Ui};
use serde_json::Value;

use super::Act;
use super::fmt::{natural, quiet, thousands};

/// The rows of a page when nothing else is chosen.
pub const SIZE: usize = 50;
const SIZES: [usize; 4] = [25, 50, 100, 200];

/// How a table is shown: by which column, in which direction, and which page.
#[derive(Clone, Debug)]
pub struct TableState {
    pub sort: Option<&'static str>,
    pub down: bool,
    /// From 1.
    pub page: usize,
    pub size: usize,
}

impl Default for TableState {
    fn default() -> Self {
        TableState {
            sort: None,
            down: false,
            page: 1,
            size: SIZE,
        }
    }
}

impl TableState {
    /// A click on the title of `column`: up, then down, then as it came.
    fn sort_by(&mut self, column: &'static str) {
        self.page = 1;
        if self.sort != Some(column) {
            (self.sort, self.down) = (Some(column), false);
        } else if !self.down {
            self.down = true;
        } else {
            self.sort = None;
        }
    }
}

/// What a row is sorted by, in a column.
pub enum Key {
    N(f64),
    T(String),
}

impl Key {
    fn cmp(&self, other: &Key) -> Ordering {
        match (self, other) {
            (Key::N(a), Key::N(b)) => a.total_cmp(b),
            (Key::T(a), Key::T(b)) => natural(a, b),
            (Key::N(_), Key::T(_)) => Ordering::Less,
            (Key::T(_), Key::N(_)) => Ordering::Greater,
        }
    }
}

type Cell<'a> = Box<dyn Fn(&mut Ui, &Value, &mut Vec<Act>) + 'a>;
type Sort<'a> = Box<dyn Fn(&Value) -> Key + 'a>;

pub struct Col<'a> {
    id: &'static str,
    title: &'static str,
    cell: Cell<'a>,
    sort: Option<Sort<'a>>,
    number: bool,
}

pub fn col<'a>(
    id: &'static str,
    title: &'static str,
    cell: impl Fn(&mut Ui, &Value, &mut Vec<Act>) + 'a,
) -> Col<'a> {
    Col {
        id,
        title,
        cell: Box::new(cell),
        sort: None,
        number: false,
    }
}

impl<'a> Col<'a> {
    pub fn sort(mut self, key: impl Fn(&Value) -> Key + 'a) -> Self {
        self.sort = Some(Box::new(key));
        self
    }

    /// Sorted, but by the backend: the rows come in order.
    pub fn sorted_elsewhere(mut self) -> Self {
        self.sort = Some(Box::new(|_| Key::N(0.0)));
        self
    }

    pub fn number(mut self) -> Self {
        self.number = true;
        self
    }
}

/// The rows that a user can select, and what tells each one apart.
pub struct Marks<'m> {
    pub marked: &'m mut HashSet<String>,
    pub key: &'m dyn Fn(&Value) -> String,
}

#[derive(Default)]
pub struct Options<'m> {
    pub empty: &'m str,
    pub marks: Option<Marks<'m>>,
    /// The rows that are shown fainter.
    pub faded: Option<&'m dyn Fn(&Value) -> bool>,
    /// The rows are a page already, in order, of this many.
    pub paged: Option<usize>,
}

/// Show `rows`, sorted and a page of them, in the columns `cols`.
pub fn table(
    ui: &mut Ui,
    name: &str,
    state: &mut TableState,
    cols: &[Col],
    rows: &[&Value],
    acts: &mut Vec<Act>,
    options: Options,
) {
    let Options {
        empty,
        mut marks,
        faded,
        paged,
    } = options;
    if rows.is_empty() && paged.is_none_or(|total| total == 0) {
        ui.label(quiet(if empty.is_empty() { "No data." } else { empty }));
        return;
    }
    let mut sorted: Vec<&Value> = rows.to_vec();
    let total = match paged {
        Some(total) => total,
        None => {
            let by = cols.iter().find(|c| Some(c.id) == state.sort);
            if let Some(key) = by.and_then(|c| c.sort.as_ref()) {
                sorted.sort_by(|a, b| {
                    let order = key(a).cmp(&key(b));
                    if state.down { order.reverse() } else { order }
                });
            }
            let pages = sorted.len().div_ceil(state.size).max(1);
            state.page = state.page.clamp(1, pages);
            let start = (state.page - 1) * state.size;
            sorted = sorted.into_iter().skip(start).take(state.size).collect();
            rows.len()
        }
    };
    if total > state.size {
        pager(ui, name, state, total);
    }
    egui::ScrollArea::horizontal()
        .id_salt(("table", name))
        .show(ui, |ui| {
            egui::Grid::new(("grid", name))
                .striped(true)
                .spacing([18.0, 6.0])
                .show(ui, |ui| {
                    if let Some(marks) = &mut marks {
                        let keys: Vec<String> = rows.iter().map(|row| (marks.key)(row)).collect();
                        let mut all = keys.iter().all(|key| marks.marked.contains(key));
                        if ui
                            .checkbox(&mut all, "")
                            .on_hover_text("Select all rows")
                            .changed()
                        {
                            for key in keys {
                                if all {
                                    marks.marked.insert(key);
                                } else {
                                    marks.marked.remove(&key);
                                }
                            }
                        }
                    }
                    for c in cols {
                        let arrow = match (state.sort == Some(c.id), state.down) {
                            (true, false) => " ↑",
                            (true, true) => " ↓",
                            _ => "",
                        };
                        let title = RichText::new(format!("{}{arrow}", c.title)).weak();
                        if c.sort.is_some() {
                            let clicked = ui.add(egui::Button::new(title).frame(false)).clicked();
                            if clicked {
                                state.sort_by(c.id);
                            }
                        } else {
                            ui.label(title);
                        }
                    }
                    ui.end_row();
                    for row in &sorted {
                        if let Some(marks) = &mut marks {
                            let key = (marks.key)(row);
                            let mut on = marks.marked.contains(&key);
                            if ui.checkbox(&mut on, "").changed() {
                                if on {
                                    marks.marked.insert(key);
                                } else {
                                    marks.marked.remove(&key);
                                }
                            }
                        }
                        let faint = faded.is_some_and(|faded| faded(row));
                        for c in cols {
                            let layout = if c.number {
                                egui::Layout::right_to_left(egui::Align::Center)
                            } else {
                                egui::Layout::left_to_right(egui::Align::Center)
                            };
                            ui.with_layout(layout, |ui| {
                                if faint {
                                    ui.multiply_opacity(0.55);
                                }
                                (c.cell)(ui, row, acts);
                            });
                        }
                        ui.end_row();
                    }
                });
        });
    if total > state.size {
        pager(ui, &format!("{name} bottom"), state, total);
    }
}

/// The pages to offer: the first, the last, and those around the one that shows. None is a gap.
fn near(page: usize, pages: usize) -> Vec<Option<usize>> {
    let mut shown: Vec<usize> = [1, page.saturating_sub(1), page, page + 1, pages]
        .into_iter()
        .filter(|p| *p >= 1 && *p <= pages)
        .collect();
    shown.sort_unstable();
    shown.dedup();
    let mut out = Vec::new();
    for (i, p) in shown.iter().enumerate() {
        if i > 0 {
            match p - shown[i - 1] {
                2 => out.push(Some(p - 1)),
                gap if gap > 2 => out.push(None),
                _ => {}
            }
        }
        out.push(Some(*p));
    }
    out
}

/// The way to the other pages of a list of `total` rows.
pub fn pager(ui: &mut Ui, name: &str, state: &mut TableState, total: usize) {
    if total <= SIZES[0] {
        return;
    }
    let pages = total.div_ceil(state.size).max(1);
    ui.horizontal(|ui| {
        let first = (state.page - 1) * state.size + 1;
        let last = total.min(state.page * state.size);
        ui.label(quiet(format!(
            "{}–{} of {}",
            thousands(first as u64),
            thousands(last as u64),
            thousands(total as u64)
        )));
        if ui
            .add_enabled(state.page > 1, egui::Button::new("‹"))
            .clicked()
        {
            state.page -= 1;
        }
        for page in near(state.page, pages) {
            match page {
                None => drop(ui.label(quiet("…"))),
                Some(page) => {
                    let text = thousands(page as u64);
                    if ui.selectable_label(page == state.page, text).clicked() {
                        state.page = page;
                    }
                }
            }
        }
        if ui
            .add_enabled(state.page < pages, egui::Button::new("›"))
            .clicked()
        {
            state.page += 1;
        }
        let mut size = state.size;
        egui::ComboBox::from_id_salt(("size", name))
            .selected_text(size.to_string())
            .width(60.0)
            .show_ui(ui, |ui| {
                for choice in SIZES {
                    ui.selectable_value(&mut size, choice, choice.to_string());
                }
            });
        if size != state.size {
            (state.size, state.page) = (size, 1);
        }
        ui.label(quiet("per page"));
    });
}

/// The rows of a list that show: those that a filter of words and a server let through.
pub fn kept<'r>(
    rows: &'r [Value],
    filter: &str,
    server: &str,
    words: impl Fn(&Value) -> Vec<String>,
) -> Vec<&'r Value> {
    let wanted: Vec<String> = filter.split_whitespace().map(str::to_lowercase).collect();
    rows.iter()
        .filter(|row| {
            let node = row["node"].as_str().unwrap_or_default();
            if !server.is_empty() && !node.is_empty() && node != server {
                return false;
            }
            let text = if wanted.is_empty() {
                String::new()
            } else {
                words(row).join(" ").to_lowercase()
            };
            wanted.iter().all(|word| text.contains(word))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pages_around_the_one_shown_are_offered() {
        let pages = |page, pages| -> Vec<Option<usize>> { near(page, pages) };
        assert_eq!(pages(1, 1), [Some(1)]);
        assert_eq!(pages(1, 3), [Some(1), Some(2), Some(3)]);
        assert_eq!(
            pages(5, 10),
            [Some(1), None, Some(4), Some(5), Some(6), None, Some(10)]
        );
        assert_eq!(
            pages(3, 10),
            [Some(1), Some(2), Some(3), Some(4), None, Some(10)]
        );
    }

    #[test]
    fn a_column_sorts_up_then_down_then_not() {
        let mut state = TableState::default();
        state.sort_by("a");
        assert_eq!((state.sort, state.down), (Some("a"), false));
        state.sort_by("a");
        assert_eq!((state.sort, state.down), (Some("a"), true));
        state.sort_by("a");
        assert_eq!(state.sort, None);
    }
}
