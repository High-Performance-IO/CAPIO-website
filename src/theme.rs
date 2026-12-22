//! The colours of the interface: 256-colour codes, which every terminal in use shows alike.
//! The interface paints its own background, so it does not depend on the theme of the terminal.

use ratatui::style::{Color, Modifier, Style};

pub const BG: Color = Color::Indexed(234);
pub const RAISED: Color = Color::Indexed(236);
pub const SELECTED: Color = Color::Indexed(24);
pub const SELECTED_IDLE: Color = Color::Indexed(238);
pub const BORDER: Color = Color::Indexed(240);
pub const TEXT: Color = Color::Indexed(252);
pub const BRIGHT: Color = Color::Indexed(231);
pub const MUTED: Color = Color::Indexed(245);
pub const FAINT: Color = Color::Indexed(240);
pub const ACCENT: Color = Color::Indexed(81);
pub const GOOD: Color = Color::Indexed(114);
pub const WARN: Color = Color::Indexed(221);
pub const HOT: Color = Color::Indexed(209);
pub const BAD: Color = Color::Indexed(203);
pub const VIOLET: Color = Color::Indexed(141);

pub fn base() -> Style {
    Style::new().fg(TEXT).bg(BG)
}

pub fn fg(color: Color) -> Style {
    Style::new().fg(color)
}

pub fn bold(color: Color) -> Style {
    Style::new().fg(color).add_modifier(Modifier::BOLD)
}

/// How bad a wait of `seconds` is.
pub fn wait(seconds: f64) -> Color {
    if seconds < 10.0 {
        TEXT
    } else if seconds < 60.0 {
        WARN
    } else {
        BAD
    }
}

/// How slow a round trip of `us` microseconds is.
pub fn latency(us: f64) -> Color {
    if us < 1_000.0 {
        GOOD
    } else if us < 10_000.0 {
        ACCENT
    } else if us < 60_000.0 {
        WARN
    } else {
        BAD
    }
}

/// The colour of the way an app reaches CAPIO.
pub fn kind(kind: &str) -> Color {
    match kind {
        "posix-memory" => ACCENT,
        "posix-fs" => VIOLET,
        "pycapio" => WARN,
        "libcapio" => GOOD,
        _ => MUTED,
    }
}
