//! What a file holds, a block at a time: its bytes in hexadecimal, and the text they make.
//!
//! A server returns the bytes it has and does not wait for the others, which show as missing.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use unicode_width::UnicodeWidthChar;

/// How many bytes a block has.
pub const BLOCK: u64 = 4096;

/// How many bytes are read before and after a block: a character may lie across its ends.
const AROUND: u64 = 3;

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

/// What the text shows for a byte.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Glyph {
    /// A character, at the first of its bytes.
    Text(char),
    /// Another byte of the character before.
    Rest,
    /// A byte that shows as a sign: a new line, a tabulation, a zero, another control character.
    Control(char),
    /// A byte that is not text.
    Binary,
    /// A byte that the server does not hold.
    Missing,
}

/// A block of a file, as the page shows it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Block {
    /// The size of the file when it was read.
    pub size: u64,
    /// Where the server holds it: "memory" or "disk".
    pub held: String,
    /// The position in the file of the first byte of the block.
    pub offset: u64,
    /// The bytes, two hexadecimal digits each, `--` for a byte that is missing.
    pub hex: String,
    /// What the text shows for each byte. Nothing for a byte in the middle of a character.
    pub glyphs: Vec<String>,
    /// What each glyph is, a letter for each byte: `t`ext, `r`est of a character, `c`ontrol,
    /// `b`inary, `m`issing.
    pub kinds: String,
}

/// The start of the block that `offset` is in, and the arguments of the READ for it.
pub fn request(offset: u64, path: &str) -> (u64, String) {
    let start = offset / BLOCK * BLOCK;
    let from = start.saturating_sub(AROUND);
    let count = start - from + BLOCK + AROUND;
    (start, format!("{from} {count} {path}"))
}

/// The block that begins at `start`, from the reply to its READ.
pub fn block(start: u64, reply: serde_json::Value) -> Result<Block> {
    let bytes: Bytes =
        serde_json::from_value(reply).context("the reply to READ is not as expected")?;
    let mut held = vec![None; (BLOCK + 2 * AROUND) as usize];
    for piece in &bytes.pieces {
        let first = piece.offset.saturating_sub(bytes.offset) as usize;
        for (index, digits) in piece.hex.as_bytes().as_chunks::<2>().0.iter().enumerate() {
            let byte = std::str::from_utf8(digits).ok();
            let byte = byte.and_then(|digits| u8::from_str_radix(digits, 16).ok());
            if let Some(cell) = held.get_mut(first + index) {
                *cell = byte;
            }
        }
    }
    let byte = |at: u64| held.get(at.checked_sub(bytes.offset)? as usize).copied()?;
    let end = bytes.size.min(start + BLOCK);
    let mut block = Block {
        size: bytes.size,
        held: bytes.held,
        offset: start,
        hex: String::new(),
        glyphs: Vec::new(),
        kinds: String::new(),
    };
    for (at, glyph) in glyphs(byte, start, end) {
        block.hex += &byte(at).map_or("--".to_string(), |byte| format!("{byte:02x}"));
        let (kind, text) = match glyph {
            Glyph::Text(c) => ('t', c.to_string()),
            Glyph::Rest => ('r', String::new()),
            Glyph::Control(c) => ('c', c.to_string()),
            Glyph::Binary => ('b', "·".to_string()),
            Glyph::Missing => ('m', " ".to_string()),
        };
        block.kinds.push(kind);
        block.glyphs.push(text);
    }
    Ok(block)
}

/// What the text shows for each byte from `start` to `end`, with its position. A character shows at
/// the first of its bytes.
fn glyphs(byte: impl Fn(u64) -> Option<u8>, start: u64, end: u64) -> Vec<(u64, Glyph)> {
    let mut at = start;
    // a character that starts before the first byte
    for back in 1..=AROUND {
        if let Some(first) = start.checked_sub(back)
            && let Some((_, length)) = character(|i| byte(first + i))
            && length > back
        {
            at = first;
            break;
        }
    }
    let mut glyphs = Vec::new();
    while at < end {
        if let Some((c, length)) = character(|i| byte(at + i)) {
            glyphs.push((at, sign(c)));
            glyphs.extend((1..length).map(|i| (at + i, Glyph::Rest)));
            at += length;
        } else {
            let glyph = byte(at).map_or(Glyph::Missing, |_| Glyph::Binary);
            glyphs.push((at, glyph));
            at += 1;
        }
    }
    glyphs.retain(|(at, _)| (start..end).contains(at));
    glyphs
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

    fn load(data: &[u8], hole: std::ops::Range<usize>, offset: u64) -> Block {
        let (start, args) = request(offset, "/f");
        block(start, read(data, hole, &args)).unwrap()
    }

    #[test]
    fn a_block_has_its_bytes_and_no_others() {
        let data: Vec<u8> = (0..10_000u32).map(|i| i as u8).collect();
        let first = load(&data, 0..0, 5);
        assert_eq!((first.offset, first.kinds.len()), (0, 4096));
        assert!(first.hex.starts_with("000102"));
        let last = load(&data, 0..0, 9_999);
        assert_eq!((last.offset, last.kinds.len()), (8192, 10_000 - 8192));
        assert!(last.hex.starts_with("000102"));
        assert_eq!(last.size, 10_000);
        assert_eq!(load(b"", 0..0, 0).hex, "");
        assert_eq!(load(b"abc", 0..0, 9_000).kinds, ""); // the file became shorter
    }

    #[test]
    fn the_text_is_utf8_and_stays_beside_its_bytes() {
        let data = "aé日\n\0".as_bytes().iter().chain(&[0xff, 0xc3]);
        let block = load(&data.copied().collect::<Vec<u8>>(), 0..0, 0);
        assert_eq!(block.kinds, "ttrtrrccbb");
        assert_eq!(block.glyphs[..5], ["a", "é", "", "日", ""]);
        assert_eq!(sign('\u{202e}'), Glyph::Control('•'));
    }

    #[test]
    fn a_character_across_two_blocks_shows_once() {
        let mut data = vec![b'x'; 4095];
        data.extend("日y".as_bytes());
        let (one, two) = (load(&data, 0..0, 0), load(&data, 0..0, 4096));
        assert_eq!(one.glyphs[4095], "日");
        assert_eq!(two.kinds, "rrt");
        assert_eq!(two.glyphs, ["", "", "y"]);
    }

    #[test]
    fn the_bytes_that_are_not_there_show_as_missing() {
        let block = load(b"abcdefgh", 2..5, 0);
        assert_eq!(block.hex, "6162------666768");
        assert_eq!(block.kinds, "ttmmmttt");
        assert!(super::block(0, json!({"no": "bytes"})).is_err());
    }
}
