//! Visual accents used by the TUI. Mirrors fzf's `--color` token
//! set, trimmed to the ones we currently render.

use std::io::Write;

use crossterm::style::Color;

#[derive(Debug, Clone, Copy)]
pub struct Theme {
    /// Default foreground (used as a fallback wherever we don't have a
    /// more specific token).
    pub fg: Color,
    /// Default background.
    pub bg: Color,
    /// Prompt prefix color.
    pub prompt: Color,
    /// Status / info line color.
    pub info: Color,
    /// Foreground for matched runes inside hits.
    pub hl: Color,
    /// Marker glyph (`*`) shown in front of marked items.
    pub marker: Color,
    /// Pointer glyph (`>`) shown in front of the cursor item.
    pub pointer: Color,
    /// Header text color.
    pub header: Color,
    /// Color of the user's current query characters.
    pub query: Color,
    /// Color of the leading column (gutter) where the pointer/marker live.
    pub gutter: Color,
    /// Border / scrollbar / separator color.
    pub border: Color,
    /// Foreground of the *selected* row's text (overrides `fg` when
    /// the cursor is on it).
    pub fg_plus: Color,
    /// Background of the selected row.
    pub bg_plus: Color,
    /// Highlight color on the selected row.
    pub hl_plus: Color,
    /// Color used for "disabled" UI bits (e.g. `--phony` indicator).
    pub disabled: Color,
}

impl Theme {
    pub const DARK: Theme = Theme {
        fg: Color::Reset,
        bg: Color::Reset,
        prompt: Color::Cyan,
        info: Color::Yellow,
        hl: Color::Red,
        marker: Color::Magenta,
        pointer: Color::Cyan,
        header: Color::Cyan,
        query: Color::Reset,
        gutter: Color::Reset,
        border: Color::DarkGrey,
        fg_plus: Color::Reset,
        bg_plus: Color::Reset,
        hl_plus: Color::Red,
        disabled: Color::DarkGrey,
    };

    pub const LIGHT: Theme = Theme {
        fg: Color::Reset,
        bg: Color::Reset,
        prompt: Color::Blue,
        info: Color::DarkYellow,
        hl: Color::DarkRed,
        marker: Color::DarkMagenta,
        pointer: Color::Blue,
        header: Color::Blue,
        query: Color::Reset,
        gutter: Color::Reset,
        border: Color::Grey,
        fg_plus: Color::Reset,
        bg_plus: Color::Reset,
        hl_plus: Color::DarkRed,
        disabled: Color::Grey,
    };

    pub const NO_COLOR: Theme = Theme {
        fg: Color::Reset,
        bg: Color::Reset,
        prompt: Color::Reset,
        info: Color::Reset,
        hl: Color::Reset,
        marker: Color::Reset,
        pointer: Color::Reset,
        header: Color::Reset,
        query: Color::Reset,
        gutter: Color::Reset,
        border: Color::Reset,
        fg_plus: Color::Reset,
        bg_plus: Color::Reset,
        hl_plus: Color::Reset,
        disabled: Color::Reset,
    };

    /// Apply a `key:color,key:color` override list on top of a base
    /// theme. Unknown keys are silently ignored — fzf does the same
    /// and it matters when users carry over an `--color` from a
    /// newer fzf. Unparseable *colors* (typos like `prompt:re` for
    /// `prompt:red`) emit a one-line stderr warning so users get a
    /// signal — silently dropping them looks like the override
    /// "didn't take" with no clue why.
    pub fn apply_overrides(mut self, spec: &str) -> Self {
        for part in spec.split(',') {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            let Some((key, val)) = part.split_once(':') else {
                continue;
            };
            let key = key.trim();
            let val = val.trim();
            let Some(color) = parse_color(val) else {
                let _ = writeln!(
                    std::io::stderr(),
                    "fuzzy-tui: --color: ignoring `{key}:{val}` (unknown color value)",
                );
                continue;
            };
            match key {
                "fg" => self.fg = color,
                "bg" => self.bg = color,
                "prompt" => self.prompt = color,
                "info" | "spinner" => self.info = color,
                "hl" => self.hl = color,
                "hl+" => self.hl_plus = color,
                "fg+" => self.fg_plus = color,
                "bg+" => self.bg_plus = color,
                "marker" => self.marker = color,
                "pointer" => self.pointer = color,
                "header" => self.header = color,
                "query" => self.query = color,
                "gutter" => self.gutter = color,
                "border" | "scrollbar" | "separator" | "label" => self.border = color,
                "disabled" => self.disabled = color,
                _ => {}
            }
        }
        self
    }
}

pub(crate) fn parse_color(name: &str) -> Option<Color> {
    // ANSI 16 + a couple of common fzf aliases.
    let c = match name.to_ascii_lowercase().as_str() {
        "default" | "reset" | "-1" => Color::Reset,
        "black" => Color::Black,
        "red" => Color::DarkRed,
        "green" => Color::DarkGreen,
        "yellow" => Color::DarkYellow,
        "blue" => Color::DarkBlue,
        "magenta" => Color::DarkMagenta,
        "cyan" => Color::DarkCyan,
        "white" => Color::Grey,
        "brightblack" | "darkgrey" | "darkgray" => Color::DarkGrey,
        "brightred" => Color::Red,
        "brightgreen" => Color::Green,
        "brightyellow" => Color::Yellow,
        "brightblue" => Color::Blue,
        "brightmagenta" => Color::Magenta,
        "brightcyan" => Color::Cyan,
        "brightwhite" => Color::White,
        s => {
            // Numeric: "9" → Color::AnsiValue(9).
            if let Ok(n) = s.parse::<u8>() {
                return Some(Color::AnsiValue(n));
            }
            return None;
        }
    };
    Some(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_color_handles_named_and_numeric() {
        assert_eq!(parse_color("red"), Some(Color::DarkRed));
        assert_eq!(parse_color("brightred"), Some(Color::Red));
        assert_eq!(parse_color("12"), Some(Color::AnsiValue(12)));
        assert_eq!(parse_color("default"), Some(Color::Reset));
        assert_eq!(parse_color("nonsense"), None);
    }

    #[test]
    fn theme_apply_overrides_replaces_only_named_tokens() {
        let t = Theme::DARK.apply_overrides("prompt:red,info:42,bogus:cyan");
        assert!(matches!(t.prompt, Color::DarkRed));
        assert!(matches!(t.info, Color::AnsiValue(42)));
        assert!(matches!(t.hl, Color::Red)); // unchanged from DARK
    }
}
