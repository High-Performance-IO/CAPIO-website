//! The window that shows what a file holds: its bytes in hexadecimal, and the text they make.
//!
//! The file is read a block at a time from the server that holds it, as the window moves over it.
//! A server returns the bytes it has and does not wait for the others, which show as missing.

use std::collections::BTreeMap;

use serde::Deserialize;
use unicode_width::UnicodeWidthChar;

/// How many bytes one request reads.
pub const BLOCK: u64 = 4096;

/// The reply to READ.
#[derive(Clone, Debug, Deserialize)]
struct Bytes {
    size: u64,
    offset: u64,
    #[serde(default)]
    held: String,
    pieces: Vec<Piece>,
}

/// Bytes that the server holds.
#[derive(Clone, Debug, Deserialize)]
struct Piece {
    offset: u64,
    hex: String,
}

/// What a cell of the text shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Glyph {
    /// A character, at the first of its bytes.
    Text(char),
    /// Another byte of the character before, which shows nothing, or which the character covers.
    Rest,
    Covered,
    /// A byte that shows as a sign: a new line, a tabulation, a zero, another control character.
    Control(char),
    /// A byte that is not text.
    Binary,
    /// A byte that the server does not hold.
    Missing,
}

/// The state of the window.
#[derive(Clone, Debug, PartialEq)]
pub struct Content {
    /// The server that is asked.
    pub node: String,
    pub path: String,
    /// The size of the file, once known.
    pub size: Option<u64>,
    /// Where the server holds it: "memory" or "disk".
    pub held: String,
    /// The first byte shown.
    pub top: u64,
    /// How many bytes make a row, and how many rows show. The drawing sets them.
    pub width: u64,
    pub rows: u64,
    /// The blocks read, by number. A byte that is not there is none.
    blocks: BTreeMap<u64, Vec<Option<u8>>>,
    /// The block asked for, until its reply.
    asked: Option<u64>,
    /// Why the last block was not read.
    pub error: Option<String>,
}

impl Content {
    pub fn new(node: String, path: String) -> Content {
        Content {
            node,
            path,
            size: None,
            held: String::new(),
            top: 0,
            width: 16,
            rows: 1,
            blocks: BTreeMap::new(),
            asked: None,
            error: None,
        }
    }

    pub fn is_reading(&self) -> bool {
        self.asked.is_some()
    }

    /// The first byte after the ones that show.
    pub fn bottom(&self) -> u64 {
        let end = self.top + self.width * self.rows;
        end.min(self.size.unwrap_or(end))
    }

    /// The arguments of the next READ that what shows needs, if any. It counts as asked.
    pub fn next(&mut self) -> Option<String> {
        if self.asked.is_some() || self.error.is_some() {
            return None;
        }
        let last = self.bottom().max(self.top + 1) - 1;
        let block = (self.top / BLOCK..=last / BLOCK).find(|b| !self.blocks.contains_key(b))?;
        self.asked = Some(block);
        Some(format!("{} {BLOCK} {}", block * BLOCK, self.path))
    }

    /// The reply to a READ of `args`, unless the window went on to something else meanwhile.
    pub fn answer(&mut self, args: &str, result: Result<serde_json::Value, String>) {
        let Some(block) = self.asked else {
            return;
        };
        if args != format!("{} {BLOCK} {}", block * BLOCK, self.path) {
            return;
        }
        self.asked = None;
        let read = result.and_then(|value| {
            serde_json::from_value::<Bytes>(value).map_err(|error| error.to_string())
        });
        let bytes = match read {
            Ok(bytes) => bytes,
            Err(error) if error.contains("invalid request code") => {
                self.error = Some(format!(
                    "{} runs a CAPIO that cannot show files yet: update it and start it again",
                    self.node
                ));
                return;
            }
            Err(error) => {
                self.error = Some(error);
                return;
            }
        };
        if self.size != Some(bytes.size) {
            // the file changed: a block that ended with it may go on now
            self.blocks.retain(|_, held| held.len() as u64 == BLOCK);
        }
        let length = bytes.size.saturating_sub(bytes.offset).min(BLOCK);
        let mut held = vec![None; length as usize];
        for piece in &bytes.pieces {
            let start = piece.offset.saturating_sub(bytes.offset) as usize;
            for (index, digits) in piece.hex.as_bytes().as_chunks::<2>().0.iter().enumerate() {
                let byte = std::str::from_utf8(digits).ok();
                let byte = byte.and_then(|digits| u8::from_str_radix(digits, 16).ok());
                if let Some(cell) = held.get_mut(start + index) {
                    *cell = byte;
                }
            }
        }
        self.blocks.insert(block, held);
        self.size = Some(bytes.size);
        self.held = bytes.held;
        self.clamp();
    }

    /// Read again what shows: a file being written changes.
    pub fn again(&mut self) {
        self.blocks.clear();
        self.asked = None;
        self.error = None;
    }

    /// Move by `rows`, down or up.
    pub fn step(&mut self, rows: i64) {
        let by = rows.unsigned_abs().saturating_mul(self.width);
        self.top = if rows < 0 {
            self.top.saturating_sub(by)
        } else {
            self.top.saturating_add(by)
        };
        self.clamp();
    }

    pub fn page(&mut self, down: bool) {
        let rows = self.rows.saturating_sub(1).max(1) as i64;
        self.step(if down { rows } else { -rows });
    }

    pub fn go_to_end(&mut self) {
        self.top = self.size.unwrap_or(0);
        self.clamp();
    }

    /// The drawing shows `rows` rows of `width` bytes.
    pub fn fit(&mut self, width: u64, rows: u64) {
        (self.width, self.rows) = (width.max(1), rows.max(1));
        self.clamp();
    }

    /// Keep the top at the start of a row, and the last row no higher than the bottom.
    fn clamp(&mut self) {
        let rows = self.size.unwrap_or(0).div_ceil(self.width);
        let last = rows.saturating_sub(self.rows) * self.width;
        self.top = (self.top / self.width * self.width).min(last);
    }

    /// The byte at `offset`: none if the block is not read yet, some none if it is missing there.
    pub fn byte(&self, offset: u64) -> Option<Option<u8>> {
        let block = self.blocks.get(&(offset / BLOCK))?;
        block.get((offset % BLOCK) as usize).copied()
    }

    /// The text of the bytes from `start` to `end`, a cell for each. A character shows at the
    /// first of its bytes, wherever the row or the block breaks.
    pub fn glyphs(&self, start: u64, end: u64) -> Vec<Glyph> {
        let held = |offset: u64| self.byte(offset).flatten();
        let mut at = start;
        // a character that starts before the first byte
        for back in 1..=3 {
            if let Some(first) = start.checked_sub(back)
                && let Some((_, length)) = character(|i| held(first + i))
                && length > back
            {
                at = first;
                break;
            }
        }
        let mut glyphs = Vec::new();
        while at < end {
            if let Some((c, length)) = character(|i| held(at + i)) {
                let covers = c.width() == Some(2);
                glyphs.push((at, sign(c)));
                for i in 1..length {
                    let rest = if i == 1 && covers {
                        Glyph::Covered
                    } else {
                        Glyph::Rest
                    };
                    glyphs.push((at + i, rest));
                }
                at += length;
            } else {
                let glyph = match held(at) {
                    Some(_) => Glyph::Binary,
                    None => Glyph::Missing,
                };
                glyphs.push((at, glyph));
                at += 1;
            }
        }
        glyphs
            .into_iter()
            .filter(|(offset, _)| (start..end).contains(offset))
            .map(|(_, glyph)| glyph)
            .collect()
    }
}

/// The UTF-8 character that starts at the first of the bytes that `byte` gives, and its length.
fn character(byte: impl Fn(u64) -> Option<u8>) -> Option<(char, u64)> {
    let first = byte(0)?;
    let length = match first {
        0..=0x7f => 1,
        0xc2..=0xdf => 2,
        0xe0..=0xef => 3,
        0xf0..=0xf4 => 4,
        _ => return None,
    };
    let bytes: Option<Vec<u8>> = (0..length).map(byte).collect();
    let c = std::str::from_utf8(&bytes?).ok()?.chars().next()?;
    Some((c, length))
}

/// How a character shows: the ones without a shape, or that change the ones around, as a sign.
fn sign(c: char) -> Glyph {
    match c {
        '\n' => Glyph::Control('↵'),
        '\t' => Glyph::Control('→'),
        '\r' => Glyph::Control('←'),
        '\0' => Glyph::Control('·'),
        // the marks that write from right to left would turn the row around
        '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => {
            Glyph::Control('•')
        }
        c if c.is_control() || c.width().unwrap_or(0) == 0 => Glyph::Control('•'),
        c => Glyph::Text(c),
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use serde_json::json;

    /// The reply of a server that holds `data`, but for the bytes in `hole`.
    pub fn read(data: &[u8], hole: std::ops::Range<usize>, args: &str) -> serde_json::Value {
        let mut words = args.splitn(3, ' ');
        let offset: usize = words.next().unwrap().parse().unwrap();
        let count: usize = words.next().unwrap().parse().unwrap();
        let end = (offset + count).min(data.len());
        let mut pieces = Vec::new();
        for (from, to) in [(offset, end.min(hole.start)), (offset.max(hole.end), end)] {
            if from < to {
                let hex: String = data[from..to].iter().map(|b| format!("{b:02x}")).collect();
                pieces.push(json!({"offset": from, "hex": hex}));
            }
        }
        json!({"path": "/f", "held": "memory", "size": data.len(), "offset": offset,
            "count": count, "pieces": pieces})
    }

    fn load(content: &mut Content, data: &[u8], hole: std::ops::Range<usize>) -> usize {
        let mut reads = 0;
        while let Some(args) = content.next() {
            content.answer(&args, Ok(read(data, hole.clone(), &args)));
            reads += 1;
        }
        reads
    }

    fn new() -> Content {
        let mut content = Content::new("a".into(), "/f".into());
        content.fit(16, 10);
        content
    }

    #[test]
    fn only_the_blocks_that_show_are_read() {
        let data: Vec<u8> = (0..20_000u32).map(|i| i as u8).collect();
        let mut content = new();
        assert_eq!(load(&mut content, &data, 0..0), 1);
        assert_eq!(content.byte(5), Some(Some(5)));
        content.page(true);
        assert_eq!((content.top, content.next()), (144, None));
        content.top = BLOCK - 32; // across two blocks
        assert_eq!(load(&mut content, &data, 0..0), 1);
        content.go_to_end();
        assert_eq!(content.bottom(), 20_000);
        assert_eq!(load(&mut content, &data, 0..0), 1);
        assert_eq!(content.byte(19_999), Some(Some(19_999u32 as u8)));
        content.step(-1_000_000);
        assert_eq!((content.top, content.next()), (0, None)); // kept
        content.again();
        assert!(content.next().is_some());
    }

    #[test]
    fn a_file_that_grows_goes_on_after_its_old_end() {
        let mut content = new();
        load(&mut content, b"0123456789", 0..0);
        content.again();
        let long = vec![b'x'; 5_000];
        load(&mut content, &long, 0..0);
        content.go_to_end();
        load(&mut content, &long, 0..0);
        assert_eq!(content.byte(4_999), Some(Some(b'x')));
        // the last block was short: it is read again when a reply says that the file is longer
        let longer = vec![b'y'; 9_000];
        content.asked = Some(0);
        let args = format!("0 {BLOCK} /f");
        content.answer(&args, Ok(read(&longer, 0..0, &args)));
        assert_eq!(content.byte(4_999), None);
    }

    #[test]
    fn the_text_is_utf8_and_stays_beside_its_bytes() {
        use Glyph::*;
        let mut content = new();
        let data = "aé日\n\0".as_bytes().iter().chain(&[0xff, 0xc3]);
        load(&mut content, &data.copied().collect::<Vec<u8>>(), 0..0);
        let all = [
            Text('a'),
            Text('é'),
            Rest,
            Text('日'),
            Covered,
            Rest,
            Control('↵'),
            Control('·'),
            Binary,
            Binary,
        ];
        assert_eq!(content.glyphs(0, 10), all);
        // a row that starts in the middle of a character
        for start in 0..10 {
            assert_eq!(content.glyphs(start, 10), all[start as usize..], "{start}");
        }
        assert_eq!(sign('\u{202e}'), Control('•'));
    }

    #[test]
    fn the_bytes_that_are_not_there_show_as_missing() {
        let mut content = new();
        load(&mut content, b"abcdefgh", 2..5);
        assert_eq!(content.byte(3), Some(None));
        assert_eq!(content.glyphs(1, 3), [Glyph::Text('b'), Glyph::Missing]);
        assert_eq!(content.byte(6), Some(Some(b'g')));
    }

    #[test]
    fn an_error_stops_the_reading_until_it_is_asked_again() {
        let mut content = new();
        let args = content.next().unwrap();
        content.answer("0 4096 /other", Ok(json!({}))); // of a window closed before
        assert!(content.is_reading());
        content.answer(&args, Err("a: invalid request code: 12".into()));
        assert!(content.error.as_ref().unwrap().contains("update it"));
        assert_eq!(content.next(), None);
        content.again();
        let args = content.next().unwrap();
        content.answer(&args, Ok(json!({"no": "bytes"})));
        assert!(content.error.is_some());
    }
}
