//! The lists of the interface: their rows, and what is selected, marked, sorted and scrolled.
//!
//! A row has a key that names the thing it shows. The selection and the marks hold keys, not
//! positions: when a refresh moves the rows, they stay on the same app or file.

use std::cmp::Ordering;
use std::collections::BTreeSet;

use ratatui::text::Line;

use crate::format::Clip;

/// What a cell is sorted by.
#[derive(Clone, Debug, PartialEq)]
pub enum Sort {
    Text(String),
    Number(f64),
}

impl Sort {
    fn compare(&self, other: &Sort) -> Ordering {
        match (self, other) {
            (Sort::Number(a), Sort::Number(b)) => a.total_cmp(b),
            (Sort::Text(a), Sort::Text(b)) => a.cmp(b),
            (Sort::Number(_), Sort::Text(_)) => Ordering::Less,
            (Sort::Text(_), Sort::Number(_)) => Ordering::Greater,
        }
    }
}

/// A cell: what it shows, and what it is sorted by.
#[derive(Clone, Debug)]
pub struct Cell {
    pub line: Line<'static>,
    pub sort: Sort,
}

impl Cell {
    /// A cell sorted by the text it shows.
    pub fn text(line: impl Into<Line<'static>>) -> Cell {
        let line = line.into();
        let text: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
        Cell {
            line,
            sort: Sort::Text(text.to_lowercase()),
        }
    }

    /// A cell sorted by a number.
    pub fn number(line: impl Into<Line<'static>>, number: f64) -> Cell {
        Cell {
            line: line.into(),
            sort: Sort::Number(number),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Row {
    pub key: String,
    pub cells: Vec<Cell>,
    /// What the filter looks in.
    pub search: String,
}

/// A column.
#[derive(Clone, Copy, Debug)]
pub struct Column {
    pub title: &'static str,
    /// Aligned to the right, as numbers are.
    pub right: bool,
    /// Whether it shrinks when the row does not fit, and which end is cut then.
    pub clip: Clip,
    pub flexible: bool,
    /// The columns with the highest number go first when there is no room; 0 always stays.
    pub optional: u8,
}

impl Column {
    pub const fn new(title: &'static str) -> Column {
        Column {
            title,
            right: false,
            clip: Clip::End,
            flexible: false,
            optional: 0,
        }
    }

    pub const fn right(mut self) -> Column {
        self.right = true;
        self
    }

    /// A column of paths: it shrinks, and keeps the end of the path.
    pub const fn path(mut self) -> Column {
        self.flexible = true;
        self.clip = Clip::Start;
        self
    }

    pub const fn optional(mut self, order: u8) -> Column {
        self.optional = order;
        self
    }
}

/// The narrowest a flexible column gets before an optional column goes.
const MIN_FLEXIBLE: usize = 24;
/// The widest a column that is not flexible gets.
const MAX_FIXED: usize = 28;
/// The columns between two cells.
pub const GAP: usize = 2;

/// The columns and the rows of a list.
#[derive(Clone, Debug, Default)]
pub struct Table {
    pub columns: Vec<Column>,
    pub rows: Vec<Row>,
    /// How many rows there are without the filter.
    pub total: usize,
}

impl Table {
    pub fn new(columns: Vec<Column>, rows: Vec<Row>) -> Table {
        Table {
            columns,
            total: rows.len(),
            rows,
        }
    }

    /// Keep the rows that hold every word of `filter`, in any order.
    pub fn filter(&mut self, filter: &str) {
        let filter = filter.to_lowercase();
        let words: Vec<&str> = filter.split_whitespace().collect();
        if !words.is_empty() {
            self.rows.retain(|row| {
                let text = row.search.to_lowercase();
                words.iter().all(|word| text.contains(word))
            });
        }
    }

    pub fn sort(&mut self, column: usize, descending: bool) {
        self.rows.sort_by(|a, b| {
            let (Some(x), Some(y)) = (a.cells.get(column), b.cells.get(column)) else {
                return Ordering::Equal;
            };
            let order = x.sort.compare(&y.sort);
            let order = if descending { order.reverse() } else { order };
            order.then_with(|| a.key.cmp(&b.key)) // so that equal rows do not swap at a refresh
        });
    }

    /// The columns that fit in `width`, each with its width.
    pub fn layout(&self, width: usize) -> Vec<(usize, usize)> {
        let natural: Vec<usize> = self
            .columns
            .iter()
            .enumerate()
            .map(|(index, column)| {
                let widest = self
                    .rows
                    .iter()
                    .filter_map(|row| row.cells.get(index))
                    .map(|cell| cell.line.width())
                    .max()
                    .unwrap_or(0)
                    .max(column.title.len() + 2); // room for the mark of the sorted column
                if column.flexible {
                    widest
                } else {
                    widest.min(MAX_FIXED.max(column.title.len() + 2))
                }
            })
            .collect();
        let mut shown: Vec<usize> = (0..self.columns.len()).collect();
        let needed = |shown: &[usize]| -> usize {
            shown
                .iter()
                .map(|&i| {
                    if self.columns[i].flexible {
                        natural[i].min(MIN_FLEXIBLE)
                    } else {
                        natural[i]
                    }
                })
                .sum::<usize>()
                + GAP * shown.len().saturating_sub(1)
        };
        while needed(&shown) > width {
            let Some(position) = (0..shown.len())
                .filter(|&p| self.columns[shown[p]].optional > 0)
                .max_by_key(|&p| self.columns[shown[p]].optional)
            else {
                break;
            };
            shown.remove(position);
        }
        // the flexible columns share what the others leave
        let flexible = shown.iter().filter(|&&i| self.columns[i].flexible).count();
        let fixed: usize = shown
            .iter()
            .filter(|&&i| !self.columns[i].flexible)
            .map(|&i| natural[i])
            .sum::<usize>()
            + GAP * shown.len().saturating_sub(1);
        let share = width.saturating_sub(fixed) / flexible.max(1);
        shown
            .into_iter()
            .map(|i| {
                let columns = if self.columns[i].flexible {
                    natural[i].min(share)
                } else {
                    natural[i]
                };
                (i, columns)
            })
            .collect()
    }
}

/// What is selected, marked, sorted and scrolled in a list.
#[derive(Clone, Debug, Default)]
pub struct ListState {
    pub key: Option<String>,
    /// Where the selected row is, or was when it went away.
    pub index: usize,
    pub offset: usize,
    pub marked: BTreeSet<String>,
    pub sort: usize,
    pub descending: bool,
    /// Whether a selection on the first row stays there when new rows come before it.
    pub follow: bool,
}

impl ListState {
    pub fn sorted(column: usize, descending: bool) -> ListState {
        ListState {
            sort: column,
            descending,
            ..Default::default()
        }
    }

    /// Find the selected row and the marks again in `rows`, after they changed.
    pub fn settle(&mut self, rows: &[Row]) {
        if !(self.follow && self.index == 0)
            && let Some(key) = &self.key
            && let Some(index) = rows.iter().position(|row| &row.key == key)
        {
            self.index = index;
        }
        self.select(self.index, rows);
        if !self.marked.is_empty() {
            let keys: BTreeSet<&String> = rows.iter().map(|row| &row.key).collect();
            self.marked.retain(|key| keys.contains(key));
        }
    }

    pub fn select(&mut self, index: usize, rows: &[Row]) {
        self.index = index.min(rows.len().saturating_sub(1));
        self.key = rows.get(self.index).map(|row| row.key.clone());
    }

    pub fn step(&mut self, by: isize, rows: &[Row]) {
        self.select(self.index.saturating_add_signed(by), rows);
    }

    /// Scroll so that the selected row is among the `height` rows shown.
    pub fn scroll(&mut self, height: usize, rows: usize) {
        self.offset = self
            .offset
            .min(self.index)
            .max((self.index + 1).saturating_sub(height))
            .min(rows.saturating_sub(height));
    }

    pub fn toggle_mark(&mut self) {
        if let Some(key) = &self.key
            && !self.marked.remove(key)
        {
            self.marked.insert(key.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(keys: &[&str]) -> Vec<Row> {
        keys.iter()
            .map(|key| Row {
                key: key.to_string(),
                cells: vec![
                    Cell::text(key.to_string()),
                    Cell::number("n", key.len() as f64),
                ],
                search: format!("{key} Server"),
            })
            .collect()
    }

    #[test]
    fn the_selection_stays_on_the_same_thing() {
        let mut state = ListState::default();
        state.settle(&rows(&["b", "c"]));
        state.step(1, &rows(&["b", "c"]));
        assert_eq!(state.key.as_deref(), Some("c"));
        state.toggle_mark();
        // a row arrives before it
        state.settle(&rows(&["a", "b", "c"]));
        assert_eq!((state.key.as_deref(), state.index), (Some("c"), 2));
        assert!(state.marked.contains("c"));
        // it goes away: the row in its place is selected, and it is not marked
        state.settle(&rows(&["a", "b"]));
        assert_eq!((state.key.as_deref(), state.index), (Some("b"), 1));
        assert!(state.marked.is_empty());
        state.settle(&[]);
        assert_eq!((state.key, state.index), (None, 0));
    }

    #[test]
    fn a_list_that_follows_stays_on_its_first_row() {
        let mut state = ListState {
            follow: true,
            ..Default::default()
        };
        state.settle(&rows(&["1"]));
        state.settle(&rows(&["2", "1"]));
        assert_eq!(state.key.as_deref(), Some("2"));
        state.step(1, &rows(&["2", "1"]));
        state.settle(&rows(&["3", "2", "1"]));
        assert_eq!(state.key.as_deref(), Some("1")); // moved away from it, it stays put
    }

    #[test]
    fn the_selected_row_is_always_shown() {
        let mut state = ListState {
            index: 9,
            ..Default::default()
        };
        state.scroll(4, 20);
        assert_eq!(state.offset, 6);
        state.index = 7;
        state.scroll(4, 20);
        assert_eq!(state.offset, 6); // still shown: nothing moves
        state.index = 2;
        state.scroll(4, 20);
        assert_eq!(state.offset, 2);
        state.scroll(40, 20);
        assert_eq!(state.offset, 0);
    }

    #[test]
    fn rows_are_filtered_by_words_and_sorted() {
        let mut table = Table::new(
            vec![Column::new("name"), Column::new("size").right()],
            rows(&["ccc", "a", "bb"]),
        );
        table.sort(1, true);
        assert_eq!(table.rows[0].key, "ccc");
        table.sort(0, false);
        assert_eq!(table.rows[0].key, "a");
        table.filter("server B");
        assert_eq!(table.rows.len(), 1);
        assert_eq!((table.rows[0].key.as_str(), table.total), ("bb", 3));
    }

    #[test]
    fn a_narrow_table_shrinks_its_paths_then_drops_columns() {
        let long = "/a/very/long/path/that/does/not/fit/in/the/table/file.bin";
        let table = Table::new(
            vec![
                Column::new("server"),
                Column::new("path").path(),
                Column::new("pid").optional(1),
                Column::new("tid").optional(2),
            ],
            vec![Row {
                key: "k".into(),
                cells: ["node-1", long, "12345", "12345"]
                    .map(|t| Cell::text(t.to_string()))
                    .to_vec(),
                search: String::new(),
            }],
        );
        assert_eq!(table.layout(200)[1], (1, long.len()));
        let shown = |width| -> Vec<usize> { table.layout(width).iter().map(|c| c.0).collect() };
        assert_eq!(shown(60), vec![0, 1, 2, 3]);
        assert_eq!(shown(46), vec![0, 1, 2]);
        assert_eq!(shown(36), vec![0, 1]);
        for width in [36, 46, 60, 200] {
            let used: usize = table.layout(width).iter().map(|c| c.1 + GAP).sum();
            assert!(used - GAP <= width);
        }
    }
}
