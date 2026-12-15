//! Colors as styles, and the glyphs per terminal.
//!
//! Every color but the accent and the cursor row is a palette slot, so the UI reads under any
//! terminal theme.

use ratatui::style::{Color, Modifier, Style as Cell};

use super::Tone;

#[derive(Clone, Copy, Debug)]
pub struct Style {
    pub muted: Color,
    pub accent: Color,
    /// Background of the cursor row.
    pub selection: Color,
    /// Text on the selection, `Tone::Current`.
    on_selection: Color,
    pub success: Color,
    pub warning: Color,
    pub error: Color,
    pub glyphs: &'static Glyphs,
    /// Muted text is also dim. The console draws dark gray with a bright bit that only the normal
    /// intensity reset clears, which ending dim sends.
    dim_muted: bool,
}

#[derive(Debug)]
pub struct Glyphs {
    pub cursor: &'static str,
    /// State marks: filled, then hollow.
    pub dot: &'static str,
    pub ring: &'static str,
    pub rule: &'static str,
    pub path: &'static str,
    pub ellipsis: &'static str,
    pub separator: &'static str,
    /// A scrollbar's track, then its thumb.
    pub scroll: [&'static str; 2],
    /// Step marks: ran, failed, skipped.
    pub ok: &'static str,
    pub fail: &'static str,
    pub skip: &'static str,
    /// Footer key names: up and down, enter, page up and down.
    pub up_down: &'static str,
    pub enter: &'static str,
    pub page_keys: &'static str,
    pub mask: &'static str,
    /// Density steps of a wordmark pixel coming into focus.
    pub focus: &'static [&'static str],
    pub spinner: &'static [&'static str],
}

pub static UNICODE: Glyphs = Glyphs {
    cursor: "▶",
    dot: "●",
    ring: "○",
    rule: "─",
    path: "›",
    ellipsis: "…",
    separator: "·",
    scroll: ["│", "┃"],
    ok: "✓",
    fail: "✕",
    skip: "·",
    up_down: "↑↓",
    enter: "⏎",
    page_keys: "⇞⇟",
    mask: "•",
    focus: &["░", "▒", "▓", "█"],
    spinner: &["◐", "◓", "◑", "◒"],
};

/// Console: every glyph is in Terminus Bold, the font the launcher sets.
/// Terminus lacks ● ○ ✓ ✕ ⏎ ⇞⇟ and the spinner's quarter blocks.
pub static CONSOLE: Glyphs = Glyphs {
    cursor: "▶",
    dot: "■",
    ring: "·",
    rule: "─",
    path: "›",
    ellipsis: "…",
    separator: "·",
    scroll: ["│", "█"],
    ok: "√",
    fail: "×",
    skip: "·",
    up_down: "↑↓",
    enter: "enter",
    page_keys: "pgup/pgdn",
    mask: "•",
    focus: &["░", "▒", "█"],
    spinner: &["│", "/", "─", "\\"],
};

impl Style {
    /// Arch blue, the cursor row on nord1. The console has slots only: bright blue, and white on
    /// blue for the cursor row, since a background takes only the first eight colors and bold is
    /// the bright slot.
    pub fn new(console: bool) -> Style {
        let blue = Color::Rgb(0x17, 0x93, 0xd1);
        let (accent, selection, on_selection) = if console {
            (Color::LightBlue, Color::Blue, Color::White)
        } else {
            (blue, Color::Rgb(0x3b, 0x42, 0x52), blue)
        };
        Style {
            muted: Color::DarkGray,
            accent,
            selection,
            on_selection,
            success: Color::Green,
            warning: Color::Yellow,
            error: Color::Red,
            glyphs: if console { &CONSOLE } else { &UNICODE },
            dim_muted: console,
        }
    }

    pub fn color(&self, tone: Tone) -> Color {
        match tone {
            Tone::Normal => Color::Reset,
            Tone::Muted => self.muted,
            Tone::Accent => self.accent,
            Tone::Current => self.on_selection,
            Tone::Ok => self.success,
            Tone::Warn => self.warning,
            Tone::Error => self.error,
        }
    }

    pub fn base(&self) -> Cell {
        Cell::new().fg(Color::Reset).bg(Color::Reset)
    }

    pub fn tone(&self, tone: Tone) -> Cell {
        let cell = self.base().fg(self.color(tone));
        match tone == Tone::Muted && self.dim_muted {
            true => cell.add_modifier(Modifier::DIM),
            false => cell,
        }
    }

    /// Bold, except on the console, which draws bold as the bright slot, another color.
    pub fn bold(&self, tone: Tone) -> Cell {
        if self.dim_muted {
            return self.tone(tone);
        }
        self.tone(tone).add_modifier(Modifier::BOLD)
    }

    pub fn spinner(&self) -> &'static str {
        let frames = self.glyphs.spinner;
        let turns = super::beats(std::time::Instant::now(), super::BEAT);
        frames[turns as usize % frames.len()]
    }
}
