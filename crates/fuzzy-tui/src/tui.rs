//! Minimal interactive fuzzy finder loop.
//!
//! Layout (rendered top-down, takes `height` rows at the bottom of the
//! current terminal):
//!
//! ```text
//!     ...                       (older results, scrolled)
//!   > selected line             (current cursor — reverse video)
//!     another match
//!     another match
//!   3/127                       (status: matched / total)
//!   > query_                    (prompt + query buffer + cursor)
//! ```
//!
//! The view never enters the alternate screen — fzf-style we draw at
//! the bottom of the existing scrollback, scroll the terminal up to
//! make room, and clear those rows on exit. This keeps the user's
//! prior shell output visible.

use std::io::{self, Write};
use std::time::Duration;

use unicode_width::UnicodeWidthChar;

use crate::ansi::Decorated;
use crate::keymap::{Key, KeyAction};

use crossterm::{
    cursor,
    event::{
        self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEvent, KeyEventKind,
        KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
    },
    style::{Attribute, Color, Print, ResetColor, SetAttribute, SetForegroundColor},
    terminal::{self, Clear, ClearType, ScrollUp},
    ExecutableCommand, QueueableCommand,
};

use fuzzy_matcher::{
    default_tiebreaks_for_scheme, select_fields, sort_key, tokenize, top_k_by, ChunkCache,
    Delimiter, Matcher, MatcherOptions, PatternMatch, Range, Scheme, Tiebreak,
};

const DEFAULT_HEIGHT: u16 = 20;

/// Whitespace inset on each side of an area. All values in
/// rows/columns; right/left are columns, top/bottom are rows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Insets {
    pub top: u16,
    pub right: u16,
    pub bottom: u16,
    pub left: u16,
}

/// Border style. `None` means no border drawn at all (zero rows/cols
/// consumed). Other styles consume one row top + bottom and one col
/// left + right.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BorderStyle {
    None,
    Sharp,
    Rounded,
    Bold,
    Double,
}

impl BorderStyle {
    /// `(top_left, top, top_right, vert, bot_left, bot, bot_right)`
    /// for the box-drawing characters.
    fn glyphs(self) -> Option<[char; 7]> {
        match self {
            BorderStyle::None => None,
            BorderStyle::Sharp => Some(['┌', '─', '┐', '│', '└', '─', '┘']),
            BorderStyle::Rounded => Some(['╭', '─', '╮', '│', '╰', '─', '╯']),
            BorderStyle::Bold => Some(['┏', '━', '┓', '┃', '┗', '━', '┛']),
            BorderStyle::Double => Some(['╔', '═', '╗', '║', '╚', '═', '╝']),
        }
    }

    fn rows(self) -> u16 {
        if self.glyphs().is_some() { 1 } else { 0 }
    }
}

/// Where the preview pane sits relative to the result list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewPlacement {
    Right,
    Left,
    Up,
    Down,
}

/// How big the preview pane is, expressed as a fraction of the
/// available area or a fixed cell count.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewSize {
    /// Percentage of the inner area (1..=99).
    Percent(u16),
    /// Fixed number of rows (for Up/Down) or columns (for Left/Right).
    Cells(u16),
}

/// Parsed `--preview-window` spec.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PreviewWindow {
    pub placement: PreviewPlacement,
    pub size: PreviewSize,
}

impl Default for PreviewWindow {
    fn default() -> Self {
        Self {
            placement: PreviewPlacement::Right,
            size: PreviewSize::Percent(50),
        }
    }
}

impl PreviewWindow {
    /// Parse `[POSITION][:SIZE]`, e.g. `right:50%`, `down:10`,
    /// `left`, `:30%`. Default position is `right`, default size 50%.
    pub fn parse(spec: &str) -> Result<Self, String> {
        let mut placement = PreviewPlacement::Right;
        let mut size = PreviewSize::Percent(50);
        let (pos, sz) = match spec.split_once(':') {
            Some((p, s)) => (p, Some(s)),
            None => (spec, None),
        };
        let pos = pos.trim();
        if !pos.is_empty() {
            placement = match pos.to_ascii_lowercase().as_str() {
                "right" => PreviewPlacement::Right,
                "left" => PreviewPlacement::Left,
                "up" | "top" => PreviewPlacement::Up,
                "down" | "bottom" => PreviewPlacement::Down,
                other => return Err(format!("unknown position {other:?}")),
            };
        }
        if let Some(s) = sz {
            let s = s.trim();
            if let Some(pct) = s.strip_suffix('%') {
                let n: u16 = pct.parse().map_err(|e| format!("invalid percent {s:?}: {e}"))?;
                if !(1..=99).contains(&n) {
                    return Err(format!("preview size {n}% must be between 1 and 99"));
                }
                size = PreviewSize::Percent(n);
            } else {
                let n: u16 = s.parse().map_err(|e| format!("invalid size {s:?}: {e}"))?;
                if n == 0 {
                    return Err("preview size must be > 0".into());
                }
                size = PreviewSize::Cells(n);
            }
        }
        Ok(Self { placement, size })
    }
}

/// How the status line is rendered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InfoMode {
    /// Status on its own row (default).
    Default,
    /// Append `<matched>/<total>` after the prompt + query.
    Inline,
    /// No status displayed.
    Hidden,
}

/// Visual accents used by the TUI. Mirrors fzf's `--color` token set,
/// trimmed to the ones we currently render.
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

    /// Apply a `key:color,key:color` override list on top of a base theme.
    /// Unknown keys are silently ignored — fzf does the same and it
    /// matters when users carry over an `--color` from a newer fzf.
    pub fn apply_overrides(mut self, spec: &str) -> Self {
        for part in spec.split(',') {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            let Some((key, val)) = part.split_once(':') else {
                continue;
            };
            let Some(color) = parse_color(val.trim()) else {
                continue;
            };
            match key.trim() {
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

    #[test]
    fn preview_window_parses_variants() {
        let w = PreviewWindow::parse("right:50%").unwrap();
        assert_eq!(w.placement, PreviewPlacement::Right);
        assert_eq!(w.size, PreviewSize::Percent(50));
        let w = PreviewWindow::parse("down:10").unwrap();
        assert_eq!(w.placement, PreviewPlacement::Down);
        assert_eq!(w.size, PreviewSize::Cells(10));
        let w = PreviewWindow::parse("left").unwrap();
        assert_eq!(w.placement, PreviewPlacement::Left);
        assert_eq!(w.size, PreviewSize::Percent(50));
        assert!(PreviewWindow::parse("right:0%").is_err());
        assert!(PreviewWindow::parse("right:200%").is_err());
        assert!(PreviewWindow::parse("nope:50%").is_err());
    }

    #[test]
    fn shell_quote_handles_quotes() {
        assert_eq!(shell_quote("foo"), "'foo'");
        assert_eq!(shell_quote("a b"), "'a b'");
        assert_eq!(shell_quote("it's"), "'it'\\''s'");
        assert_eq!(shell_quote(""), "''");
    }

    #[test]
    fn truncation_drops_positions_in_dropped_suffix() {
        // 16-rune line, truncated to width 8 with `..` ellipsis →
        // 6 original runes survive ("012345"), positions 10 and 15
        // would land on the ellipsis if not dropped.
        let line = "0123456789ABCDEF";
        let (out, kept) = truncate_to_width(line, 8, "..");
        assert_eq!(out, "012345..");
        assert_eq!(kept, 6);
        let positions = vec![0_usize, 5, 10, 15];
        let filtered: Vec<usize> = positions
            .into_iter()
            .filter(|i| *i < kept)
            .collect();
        assert_eq!(filtered, vec![0, 5]);
    }

    #[test]
    fn expand_tabs_pads_to_next_stop() {
        assert_eq!(expand_tabs("a\tb", 8, 0), "a       b");
        assert_eq!(expand_tabs("ab\tcd", 4, 0), "ab  cd");
        assert_eq!(expand_tabs("\tx", 4, 2), "  x");
        assert_eq!(expand_tabs("nope", 8, 0), "nope");
    }

    #[test]
    fn truncate_drops_with_ellipsis() {
        // No truncation: returns the input plus its rune count.
        assert_eq!(
            truncate_to_width("hello world", 11, ".."),
            ("hello world".to_string(), 11)
        );
        // Truncated: 5 runes survive ("hello") plus the ellipsis.
        assert_eq!(
            truncate_to_width("hello world", 7, ".."),
            ("hello..".to_string(), 5)
        );
        // wide chars: "字" is 2 cols, only 2 fit before the ellipsis.
        assert_eq!(
            truncate_to_width("字字字abc", 7, ".."),
            ("字字..".to_string(), 2)
        );
    }
}

fn parse_color(name: &str) -> Option<Color> {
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

pub struct InteractiveOptions {
    pub matcher_opts: MatcherOptions,
    pub initial_query: String,
    pub scheme: Scheme,
    pub multi: bool,
    pub prompt: String,
    pub header_lines: Vec<String>,
    pub reverse: bool,
    /// Number of terminal rows the pane occupies. Minimum 4.
    pub height: u16,
    /// If true, cursor wraps from top↔bottom.
    pub cycle: bool,
    /// Visual theme.
    pub theme: Theme,
    /// Treat input lines as containing ANSI SGR sequences: strip for
    /// matching, replay for display.
    pub ansi: bool,
    /// Status line placement.
    pub info: InfoMode,
    /// Field projection for *display only* (`--with-nth`). Empty means
    /// show inputs verbatim.
    pub with_nth: Vec<Range>,
    /// Delimiter used for `with_nth` tokenization (typically the same
    /// as the one used for `--nth`).
    pub with_nth_delim: Delimiter,
    /// Whitespace OUTSIDE the border, inside the pane.
    pub margin: Insets,
    /// Whitespace INSIDE the border, around the content.
    pub padding: Insets,
    /// Border style around the content (default: none).
    pub border: BorderStyle,
    /// Optional label rendered on the top border.
    pub border_label: String,
    /// Blank rows between items in the list.
    pub gap: u16,
    /// String shown at the end of a truncated line (default `..`).
    pub ellipsis: String,
    /// If true, reverse-highlight the whole cursor row (not just hits).
    pub highlight_line: bool,
    /// Suppress the bold attr on highlighted hits.
    pub no_bold: bool,
    /// Use ASCII pointer/marker glyphs only.
    pub no_unicode: bool,
    /// Tab stop width in display columns.
    pub tabstop: u16,
    /// Enable mouse handling (click + scroll). Default true.
    pub mouse: bool,
    /// User-supplied key bindings; layered on top of defaults.
    pub bindings: Vec<(Key, Vec<KeyAction>)>,
    /// Extra accept keys (`--expect`). When one of these is pressed we
    /// emit Outcome::Selected and remember which key triggered it so
    /// the caller can prefix the output.
    pub expect_keys: Vec<Key>,
    /// Optional preview command. `{}` in the string is replaced with
    /// the cursor item (shell-quoted) and the output is shown in a
    /// side pane.
    pub preview_cmd: Option<String>,
    /// Where the preview pane sits and how big it is.
    pub preview_window: PreviewWindow,
    /// Loaded query history (oldest first). The
    /// `previous-history` / `next-history` actions walk this list.
    pub history: Vec<String>,
    /// Optional channel that streams more input lines in. The event
    /// loop drains it each tick and appends to the matcher's input
    /// list. `None` means "input is fully provided up front".
    pub input_rx: Option<std::sync::mpsc::Receiver<String>>,
    /// `--disabled` initial state. Toggled at runtime by the
    /// `enable-search` / `disable-search` / `toggle-search` actions.
    pub search_disabled: bool,
    /// `--no-sort` initial state. Toggled at runtime by `toggle-sort`.
    pub sort_disabled: bool,
    /// `--track` — keep the cursor on the same item across rescans.
    pub track_cursor: bool,
    /// Set the terminal window title to "fuzzy-tui" while running.
    pub set_title: bool,
}

impl Default for InteractiveOptions {
    fn default() -> Self {
        Self {
            matcher_opts: MatcherOptions::default(),
            initial_query: String::new(),
            scheme: Scheme::Default,
            multi: false,
            prompt: "> ".to_string(),
            header_lines: Vec::new(),
            reverse: false,
            height: DEFAULT_HEIGHT,
            cycle: false,
            theme: Theme::DARK,
            ansi: false,
            info: InfoMode::Default,
            with_nth: Vec::new(),
            with_nth_delim: Delimiter::default(),
            margin: Insets::default(),
            padding: Insets::default(),
            border: BorderStyle::None,
            border_label: String::new(),
            gap: 0,
            ellipsis: "..".to_string(),
            highlight_line: false,
            no_bold: false,
            no_unicode: false,
            tabstop: 8,
            mouse: true,
            bindings: Vec::new(),
            expect_keys: Vec::new(),
            preview_cmd: None,
            preview_window: PreviewWindow::default(),
            history: Vec::new(),
            input_rx: None,
            search_disabled: false,
            sort_disabled: false,
            track_cursor: false,
            set_title: true,
        }
    }
}

#[derive(Debug)]
pub enum Outcome {
    /// User accepted a selection — print it on stdout and exit 0.
    /// `lines` carries every accepted line (length 1 for single-select,
    /// 0..N for multi-select), and `query` is the final query buffer.
    /// `expect_key` is set when an `--expect` key triggered the accept;
    /// callers prefix it on the first output line.
    Selected {
        lines: Vec<String>,
        query: String,
        expect_key: Option<String>,
    },
    /// User cancelled (Esc / Ctrl-C / Ctrl-D / Ctrl-Q).
    Cancelled { query: String },
}

/// Drive an interactive fuzzy session against the given inputs.
pub fn run(inputs: Vec<String>, opts: InteractiveOptions) -> io::Result<Outcome> {
    let mut tty = open_tty_writer()?;
    let _raw = RawGuard::enter()?;
    let _mouse = if opts.mouse {
        Some(MouseGuard::enter(&mut tty)?)
    } else {
        None
    };
    let _title = if opts.set_title {
        Some(TitleGuard::set(&mut tty, "fuzzy-tui")?)
    } else {
        None
    };
    let height = opts.height.max(4);
    // Reserve `height` rows by scrolling the buffer up and parking the
    // cursor at the top of the cleared area.
    tty.queue(ScrollUp(height))?;
    let mut top = compute_top(height)?;

    // If --ansi is on, decompose every input line so the matcher sees
    // visible text and we still have the SGR escapes for rendering.
    let (inputs, originals, decorations) = if opts.ansi {
        let mut visibles = Vec::with_capacity(inputs.len());
        let mut decs = Vec::with_capacity(inputs.len());
        let originals = inputs.clone();
        for line in &inputs {
            let d = Decorated::parse(line);
            visibles.push(d.visible);
            decs.push(d.decorations);
        }
        (visibles, originals, decs)
    } else {
        (inputs, Vec::new(), Vec::new())
    };

    // Build display projections if --with-nth is set. Done once on the
    // input list (matcher's `inputs`, post-ANSI-strip) since neither
    // delimiter nor with_nth changes mid-session.
    let displays: Vec<String> = if opts.with_nth.is_empty() {
        Vec::new()
    } else {
        inputs
            .iter()
            .map(|line| {
                let toks = tokenize(line, &opts.with_nth_delim);
                let sel = select_fields(&toks, &opts.with_nth);
                sel.into_iter().map(|t| t.text).collect::<String>()
            })
            .collect()
    };

    let tiebreaks = default_tiebreaks_for_scheme(opts.scheme);
    let mut state = State::new(inputs, opts.matcher_opts, tiebreaks);
    state.originals = originals;
    state.decorations = decorations;
    state.displays = displays;
    state.multi = opts.multi;
    state.prompt = opts.prompt;
    state.header_lines = opts.header_lines;
    state.reverse = opts.reverse;
    state.height = height;
    state.cycle = opts.cycle;
    state.theme = opts.theme;
    state.info = opts.info;
    state.margin = opts.margin;
    state.padding = opts.padding;
    state.border = opts.border;
    state.border_label = opts.border_label;
    state.gap = opts.gap;
    state.ellipsis = opts.ellipsis;
    state.highlight_line = opts.highlight_line;
    state.no_bold = opts.no_bold;
    state.no_unicode = opts.no_unicode;
    state.tabstop = opts.tabstop.max(1);
    state.bindings = opts.bindings.into_iter().collect();
    state.expect_keys = opts.expect_keys;
    state.preview_cmd = opts.preview_cmd;
    state.preview_window = opts.preview_window;
    state.history = opts.history;
    state.search_disabled = opts.search_disabled;
    state.sort_disabled = opts.sort_disabled;
    state.track_cursor = opts.track_cursor;
    let input_rx = opts.input_rx;
    if !opts.initial_query.is_empty() {
        state.set_query(opts.initial_query);
    }

    let outcome = loop {
        // Drain any newly-arrived input from the streaming reader
        // before rendering so the user sees items as they appear.
        if let Some(rx) = input_rx.as_ref() {
            let mut grew = false;
            while let Ok(line) = rx.try_recv() {
                state.inputs.push(line);
                grew = true;
            }
            if grew {
                state.refresh_hits();
            }
        }
        render(&mut tty, &mut state, top)?;
        tty.flush()?;
        // Poll briefly so we re-render to show streamed-in items
        // even when the user isn't typing.
        let poll_ms = if input_rx.is_some() { 50 } else { 500 };
        if !event::poll(Duration::from_millis(poll_ms))? {
            continue;
        }
        match event::read()? {
            Event::Key(key) => {
                if key.kind != KeyEventKind::Press {
                    continue;
                }
                // --expect: a matching key short-circuits to Accept and
                // gets reported to the caller by name.
                let normalized = Key::from_event(key);
                if state.expect_keys.contains(&normalized) {
                    let name = crate::keymap::format_key(&normalized);
                    let lines = state.accepted_lines();
                    break Outcome::Selected {
                        lines,
                        query: state.query.clone(),
                        expect_key: Some(name),
                    };
                }
                match handle_key(&mut state, key) {
                    Action::Continue => {}
                    Action::Accept => {
                        let lines = state.accepted_lines();
                        break Outcome::Selected {
                            lines,
                            query: state.query.clone(),
                            // Plain Enter (or a custom-bound Accept) —
                            // emit an empty key on the first line when
                            // --expect is in use, so the position of
                            // every subsequent line stays predictable.
                            expect_key: if state.expect_keys.is_empty() {
                                None
                            } else {
                                Some(String::new())
                            },
                        };
                    }
                    Action::Cancel => {
                        break Outcome::Cancelled {
                            query: state.query.clone(),
                        };
                    }
                    Action::Suspend => {
                        suspend_to_shell(&mut tty, opts.mouse, top, height)?;
                        // Pane footprint may have moved while we were
                        // suspended; recompute and force a redraw.
                        top = compute_top(height)?;
                    }
                }
            }
            Event::Resize(_, _) => {
                // Recompute the pane's top row from the new terminal
                // height. The list/header/status/prompt layout is
                // already height-relative, so updating `top` is enough.
                top = compute_top(height)?;
                // Wipe the old footprint so leftover artefacts from
                // the prior layout don't linger.
                cleanup(&mut tty, top, height)?;
            }
            Event::Mouse(m) => {
                if let Some(act) = handle_mouse(&mut state, m) {
                    match act {
                        Action::Continue => {}
                        Action::Accept => {
                            let lines = state.accepted_lines();
                            break Outcome::Selected {
                                lines,
                                query: state.query.clone(),
                                expect_key: if state.expect_keys.is_empty() {
                                    None
                                } else {
                                    Some(String::new())
                                },
                            };
                        }
                        Action::Cancel => {
                            break Outcome::Cancelled {
                                query: state.query.clone(),
                            };
                        }
                        Action::Suspend => {
                            // (Mouse can't trigger this today, but
                            // future bindings could.)
                            suspend_to_shell(&mut tty, opts.mouse, top, height)?;
                            top = compute_top(height)?;
                        }
                    }
                }
            }
            _ => {}
        }
    };
    cleanup(&mut tty, top, height)?;
    Ok(outcome)
}

struct State {
    /// Visible text — what the matcher sees and what `render` prints
    /// between decoration runs.
    inputs: Vec<String>,
    /// Original line (with ANSI escapes), used as the accepted output
    /// when `--ansi` is on. Empty when --ansi is off (we just clone
    /// `inputs[i]` in that case).
    originals: Vec<String>,
    /// Per-line decoration runs. Empty when --ansi is off.
    decorations: Vec<Vec<(usize, String)>>,
    /// Per-line display string when `--with-nth` is set. Empty
    /// otherwise (then we render `inputs[i]` directly). Built once at
    /// startup since neither delimiter nor with_nth changes mid-session.
    displays: Vec<String>,
    matcher: Matcher,
    /// Refinement bitmap cache. One per session — cleared if `inputs`
    /// is ever re-seated (we don't currently support that, but the
    /// API is set up for it).
    cache: ChunkCache,
    tiebreaks: Vec<Tiebreak>,
    query: String,
    /// Cached match results, sorted, freshest scan.
    hits: Vec<Hit>,
    /// Cursor (highlighted item) within `hits`.
    cursor: usize,
    /// Multi-select mode toggle.
    multi: bool,
    /// Indices into `inputs` that the user has marked (Tab). Insertion
    /// order is preserved on accept.
    marks: Vec<usize>,
    /// Prompt string rendered before the query buffer.
    prompt: String,
    /// Static header lines rendered above the list (or below in reverse).
    header_lines: Vec<String>,
    /// Reverse layout: prompt + header at the top, list below.
    reverse: bool,
    /// Pane height in rows.
    height: u16,
    /// Whether cursor wraps top↔bottom.
    cycle: bool,
    /// Visual theme.
    theme: Theme,
    /// Status line placement.
    info: InfoMode,
    /// Outside-border whitespace inside the pane.
    margin: Insets,
    /// Inside-border whitespace around the content.
    padding: Insets,
    /// Border style.
    border: BorderStyle,
    /// Optional top-border label.
    border_label: String,
    /// Blank rows between items.
    gap: u16,
    /// Truncation marker.
    ellipsis: String,
    /// Reverse-highlight the entire cursor row.
    highlight_line: bool,
    /// Suppress bold on hit highlight.
    no_bold: bool,
    /// ASCII-only pointer/marker glyphs.
    no_unicode: bool,
    /// Tab stop width.
    tabstop: u16,
    /// User-supplied key bindings.
    bindings: std::collections::HashMap<Key, Vec<KeyAction>>,
    /// Extra accept keys (`--expect`).
    expect_keys: Vec<Key>,
    /// Optional preview command template.
    preview_cmd: Option<String>,
    /// Preview pane placement + size.
    preview_window: PreviewWindow,
    /// Async preview state. Carries the line_idx the worker is
    /// running for, a shared output buffer the worker appends to,
    /// and the child handle so we can kill the prior preview when
    /// the cursor moves.
    preview: AsyncPreview,
    /// Persistent query history (oldest first).
    history: Vec<String>,
    /// Whether matching is currently active. Toggled by --disabled
    /// and the enable/disable/toggle-search actions. When off, every
    /// input is rendered with score 0 and no positions.
    search_disabled: bool,
    /// Whether sort by score is on. Toggled by --no-sort and the
    /// `toggle-sort` action.
    sort_disabled: bool,
    /// Whether to follow the same item across rescans (--track).
    track_cursor: bool,
    /// `Some(i)` while the user is browsing history (i indexes
    /// `history`); `None` when the live query is in effect.
    history_idx: Option<usize>,
    /// The live query, stashed when the user steps into history so
    /// `next-history` past the newest entry restores it.
    history_buffer: String,
    /// Cursor position within the query, in **rune** units.
    cursor_pos: usize,
    /// Last-rendered list viewport — terminal-row of the first list
    /// row, items-per-viewport, index of the first visible item, and
    /// row stride. Used to map mouse clicks to list items.
    last_list_view: ListView,
}

#[derive(Debug, Clone, Copy, Default)]
struct ListView {
    top_row: u16,
    items: usize,
    first: usize,
    stride: usize,
}

#[derive(Clone)]
struct Hit {
    line_idx: usize,
    positions: Option<Vec<usize>>,
}

enum Action {
    Continue,
    Accept,
    Cancel,
    /// Bubble up so the event loop can tear down terminal state,
    /// raise SIGTSTP, and re-arm on resume.
    Suspend,
}

impl State {
    fn new(inputs: Vec<String>, opts: MatcherOptions, tiebreaks: Vec<Tiebreak>) -> Self {
        // We always want positions for highlighting in the TUI.
        let mut opts = opts;
        opts.pattern.with_pos = true;
        let matcher = Matcher::new("", opts);
        let mut s = Self {
            inputs,
            originals: Vec::new(),
            decorations: Vec::new(),
            displays: Vec::new(),
            matcher,
            cache: ChunkCache::new(),
            tiebreaks,
            query: String::new(),
            hits: Vec::new(),
            cursor: 0,
            multi: false,
            marks: Vec::new(),
            prompt: "> ".to_string(),
            header_lines: Vec::new(),
            reverse: false,
            height: DEFAULT_HEIGHT,
            cycle: false,
            theme: Theme::DARK,
            info: InfoMode::Default,
            margin: Insets::default(),
            padding: Insets::default(),
            border: BorderStyle::None,
            border_label: String::new(),
            gap: 0,
            ellipsis: "..".to_string(),
            highlight_line: false,
            no_bold: false,
            no_unicode: false,
            tabstop: 8,
            bindings: std::collections::HashMap::new(),
            expect_keys: Vec::new(),
            preview_cmd: None,
            preview_window: PreviewWindow::default(),
            preview: AsyncPreview::default(),
            history: Vec::new(),
            history_idx: None,
            history_buffer: String::new(),
            search_disabled: false,
            sort_disabled: false,
            track_cursor: false,
            cursor_pos: 0,
            last_list_view: ListView::default(),
        };
        s.refresh_hits();
        s
    }

    fn set_query(&mut self, q: String) {
        if q == self.query {
            return;
        }
        self.query = q;
        self.cursor_pos = self.query.chars().count();
        self.matcher.set_query(&self.query);
        self.refresh_hits();
    }

    /// Apply a closure that may mutate `query` + `cursor_pos`, then
    /// re-parse + refresh hits if the query actually changed. Any
    /// in-flight history navigation is torn down — typing puts the
    /// user back in "live edit" mode.
    fn edit<F: FnOnce(&mut String, &mut usize)>(&mut self, f: F) {
        let before = self.query.clone();
        f(&mut self.query, &mut self.cursor_pos);
        let len = self.query.chars().count();
        if self.cursor_pos > len {
            self.cursor_pos = len;
        }
        if self.query != before {
            self.history_idx = None;
            self.history_buffer.clear();
            self.matcher.set_query(&self.query);
            self.refresh_hits();
        }
    }

    fn insert_char(&mut self, ch: char) {
        self.edit(|q, pos| {
            let byte_pos = char_index_to_byte(q, *pos);
            q.insert(byte_pos, ch);
            *pos += 1;
        });
    }

    fn delete_before(&mut self) {
        self.edit(|q, pos| {
            if *pos == 0 {
                return;
            }
            let prev = *pos - 1;
            let from = char_index_to_byte(q, prev);
            let to = char_index_to_byte(q, *pos);
            q.drain(from..to);
            *pos = prev;
        });
    }

    fn delete_after(&mut self) {
        self.edit(|q, pos| {
            let len = q.chars().count();
            if *pos >= len {
                return;
            }
            let from = char_index_to_byte(q, *pos);
            let to = char_index_to_byte(q, *pos + 1);
            q.drain(from..to);
        });
    }

    fn delete_word_before(&mut self) {
        self.edit(|q, pos| {
            // Skip trailing whitespace, then characters, mirroring
            // readline's Ctrl-W.
            let mut p = *pos;
            while p > 0 {
                let prev = p - 1;
                if !nth_char(q, prev).map_or(true, |c| c.is_whitespace()) {
                    break;
                }
                p -= 1;
            }
            while p > 0 {
                let prev = p - 1;
                if nth_char(q, prev).map_or(true, |c| c.is_whitespace()) {
                    break;
                }
                p -= 1;
            }
            let from = char_index_to_byte(q, p);
            let to = char_index_to_byte(q, *pos);
            q.drain(from..to);
            *pos = p;
        });
    }

    fn clear_query(&mut self) {
        self.edit(|q, pos| {
            q.clear();
            *pos = 0;
        });
    }

    fn move_cursor_in_query(&mut self, delta: i32) {
        let len = self.query.chars().count() as i32;
        let mut p = self.cursor_pos as i32 + delta;
        p = p.clamp(0, len);
        self.cursor_pos = p as usize;
    }

    fn cursor_to_start(&mut self) {
        self.cursor_pos = 0;
    }

    fn cursor_to_end(&mut self) {
        self.cursor_pos = self.query.chars().count();
    }

    /// Step one entry back in history. Stashes the live query the
    /// first time we leave it so `next_history` past the end restores it.
    fn previous_history(&mut self) {
        if self.history.is_empty() {
            return;
        }
        let new_idx = match self.history_idx {
            None => {
                self.history_buffer = self.query.clone();
                self.history.len() - 1
            }
            Some(0) => 0,
            Some(i) => i - 1,
        };
        self.history_idx = Some(new_idx);
        let entry = self.history[new_idx].clone();
        self.set_query(entry);
    }

    /// Step one entry forward. At the newest entry, one more `next`
    /// returns to the live query buffer.
    fn next_history(&mut self) {
        let Some(i) = self.history_idx else { return };
        if i + 1 >= self.history.len() {
            self.history_idx = None;
            let live = std::mem::take(&mut self.history_buffer);
            self.set_query(live);
        } else {
            self.history_idx = Some(i + 1);
            let entry = self.history[i + 1].clone();
            self.set_query(entry);
        }
    }

    fn refresh_hits(&mut self) {
        // Snapshot which line_idx the cursor currently points at so we
        // can re-anchor on it after the rescan if --track is on.
        let tracked: Option<usize> = if self.track_cursor && !self.hits.is_empty() {
            Some(self.hits[self.cursor].line_idx)
        } else {
            None
        };

        if self.search_disabled {
            self.hits = (0..self.inputs.len())
                .map(|i| Hit { line_idx: i, positions: None })
                .collect();
        } else {
            let raw = self.matcher.scan_par_with_cache(&self.inputs, &self.cache);
            // For large match lists, use a top-K heap instead of a full
            // sort. K is generous (HIT_CAP = 5000) so users can still
            // scroll well past the visible window. The user can still
            // see *all* matches via --no-sort or by typing a more
            // specific query.
            const HIT_CAP: usize = 5000;
            let raw_with_idx: Vec<(usize, PatternMatch)> = raw;
            let need_top_k = !self.sort_disabled && raw_with_idx.len() > HIT_CAP;

            self.hits = if self.sort_disabled {
                raw_with_idx
                    .into_iter()
                    .map(|(idx, m)| Hit { line_idx: idx, positions: m.positions })
                    .collect()
            } else if need_top_k {
                // Snapshot inputs + tiebreaks for the closure.
                let inputs = &self.inputs;
                let tiebreaks = &self.tiebreaks;
                let top = top_k_by(raw_with_idx, HIT_CAP, |(idx, m)| {
                    sort_key_for(m, &inputs[*idx], tiebreaks, *idx)
                });
                top.into_iter()
                    .map(|(idx, m)| Hit { line_idx: idx, positions: m.positions })
                    .collect()
            } else {
                let mut hits: Vec<_> = raw_with_idx
                    .into_iter()
                    .map(|(idx, m)| {
                        let line = &self.inputs[idx];
                        (sort_key_for(&m, line, &self.tiebreaks, idx), m, idx)
                    })
                    .collect();
                hits.sort_by(|a, b| a.0.cmp(&b.0));
                hits.into_iter()
                    .map(|(_, m, idx)| Hit { line_idx: idx, positions: m.positions })
                    .collect()
            };
        }

        // Re-anchor the cursor on the tracked item if it survived
        // the rescan; otherwise clamp.
        if let Some(target) = tracked {
            if let Some(pos) = self.hits.iter().position(|h| h.line_idx == target) {
                self.cursor = pos;
            } else {
                self.cursor = self.cursor.min(self.hits.len().saturating_sub(1));
            }
        } else {
            self.cursor = self.cursor.min(self.hits.len().saturating_sub(1));
        }
    }

    fn selected_line(&self) -> &str {
        if self.hits.is_empty() {
            return "";
        }
        let idx = self.hits[self.cursor].line_idx;
        self.original_or_visible(idx)
    }

    /// If `--ansi` was on, the original (decorated) line; otherwise the
    /// visible text. Used for accept/output so users get the raw input
    /// they piped in.
    fn original_or_visible(&self, idx: usize) -> &str {
        if self.originals.is_empty() {
            &self.inputs[idx]
        } else {
            &self.originals[idx]
        }
    }

    fn move_cursor(&mut self, delta: i32) {
        if self.hits.is_empty() {
            return;
        }
        let len = self.hits.len() as i32;
        let mut c = self.cursor as i32 + delta;
        if self.cycle {
            // Wrap modulo len; rust's `%` on negatives keeps the sign,
            // so add `len` first.
            c = ((c % len) + len) % len;
        } else {
            c = c.clamp(0, len - 1);
        }
        self.cursor = c as usize;
    }

    /// Toggle the mark for the line currently under the cursor.
    /// No-op when not in multi mode or when the list is empty.
    fn toggle_mark(&mut self) {
        if !self.multi || self.hits.is_empty() {
            return;
        }
        let idx = self.hits[self.cursor].line_idx;
        if let Some(pos) = self.marks.iter().position(|&m| m == idx) {
            self.marks.remove(pos);
        } else {
            self.marks.push(idx);
        }
    }

    /// Lines to emit on accept: every marked line in mark-order, or
    /// (if nothing marked) the current cursor line.
    fn accepted_lines(&self) -> Vec<String> {
        if self.marks.is_empty() {
            if self.hits.is_empty() {
                Vec::new()
            } else {
                vec![self.selected_line().to_string()]
            }
        } else {
            self.marks
                .iter()
                .map(|&i| self.original_or_visible(i).to_string())
                .collect()
        }
    }

    fn is_marked(&self, line_idx: usize) -> bool {
        self.marks.iter().any(|&m| m == line_idx)
    }
}

/// Translate a rune index to a byte offset inside `s`. `pos` may equal
/// `s.chars().count()` to mean "one past the end".
fn char_index_to_byte(s: &str, pos: usize) -> usize {
    s.char_indices().nth(pos).map(|(b, _)| b).unwrap_or(s.len())
}

/// Display columns of `s` (sum of unicode widths). Treats control
/// chars as zero-width — they shouldn't appear in our prompts but
/// silently dropping them beats panicking on weird input.
fn display_width(s: &str) -> usize {
    s.chars().map(|c| c.width().unwrap_or(0)).sum()
}

/// Display columns of the first `rune_count` runes of `s`. Used to
/// translate the in-query rune cursor into a terminal column.
fn display_width_prefix(s: &str, rune_count: usize) -> usize {
    s.chars()
        .take(rune_count)
        .map(|c| c.width().unwrap_or(0))
        .sum()
}

fn nth_char(s: &str, n: usize) -> Option<char> {
    s.chars().nth(n)
}

fn sort_key_for(m: &PatternMatch, line: &str, tbs: &[Tiebreak], idx: usize) -> Vec<u16> {
    let mut k = sort_key(m.score, m, line, tbs);
    k.push(((idx as u32) >> 16) as u16);
    k.push(((idx as u32) & 0xFFFF) as u16);
    k
}

// ---------------------------------------------------------------------------
// I/O helpers
// ---------------------------------------------------------------------------

fn handle_key(state: &mut State, key: KeyEvent) -> Action {
    let normalized = Key::from_event(key);

    // 1. User binding wins.
    if let Some(actions) = state.bindings.get(&normalized).cloned() {
        return run_actions(state, &actions);
    }

    // 2. Otherwise dispatch the default action for this key.
    let default = default_action_for(&normalized, &key);
    run_actions(state, &default)
}

/// The default action(s) for a key when no user binding overrides it.
fn default_action_for(k: &Key, raw: &KeyEvent) -> Vec<KeyAction> {
    use KeyAction::*;
    let ctrl = k.mods.contains(KeyModifiers::CONTROL);
    let shift = k.mods.contains(KeyModifiers::SHIFT);
    match (k.code, ctrl) {
        (KeyCode::Esc, _) => vec![Abort],
        (KeyCode::Char('c'), true) | (KeyCode::Char('q'), true) => vec![Abort],
        (KeyCode::Char('d'), true) => vec![DeleteCharOrAbort],
        (KeyCode::Enter, _) => vec![Accept],
        (KeyCode::Tab, _) => vec![Toggle, if shift { Up } else { Down }],
        (KeyCode::BackTab, _) => vec![Toggle, Up],
        (KeyCode::Up, _) | (KeyCode::Char('p'), true) | (KeyCode::Char('k'), true) => vec![Up],
        (KeyCode::Down, _) | (KeyCode::Char('n'), true) | (KeyCode::Char('j'), true) => vec![Down],
        (KeyCode::Left, _) | (KeyCode::Char('b'), true) => vec![BackwardChar],
        (KeyCode::Right, _) | (KeyCode::Char('f'), true) => vec![ForwardChar],
        (KeyCode::Home, _) | (KeyCode::Char('a'), true) => vec![BeginningOfLine],
        (KeyCode::End, _) | (KeyCode::Char('e'), true) => vec![EndOfLine],
        (KeyCode::PageUp, _) => vec![PageUp],
        (KeyCode::PageDown, _) => vec![PageDown],
        (KeyCode::Backspace, _) | (KeyCode::Char('h'), true) => vec![BackwardDeleteChar],
        (KeyCode::Delete, _) => vec![DeleteChar],
        (KeyCode::Char('w'), true) => vec![BackwardKillWord],
        (KeyCode::Char('u'), true) => vec![ClearQuery],
        (KeyCode::Char('z'), true) => vec![Suspend],
        (KeyCode::Char(_), false) => {
            // Self-insert. Pull the character from the *raw* event so
            // we get the original case (Key::from_event lowercases).
            if let KeyCode::Char(ch) = raw.code {
                vec![SelfInsert(ch)]
            } else {
                vec![Ignore]
            }
        }
        _ => vec![Ignore],
    }
}

fn run_actions(state: &mut State, actions: &[KeyAction]) -> Action {
    for a in actions {
        match dispatch_action(state, a) {
            Action::Continue => continue,
            other => return other,
        }
    }
    Action::Continue
}

fn dispatch_action(state: &mut State, action: &KeyAction) -> Action {
    use KeyAction::*;
    match action {
        Up => state.move_cursor(-1),
        Down => state.move_cursor(1),
        PageUp => state.move_cursor(-(state.last_list_view.items.max(1) as i32)),
        PageDown => state.move_cursor(state.last_list_view.items.max(1) as i32),
        First => state.cursor = 0,
        Last => {
            if !state.hits.is_empty() {
                state.cursor = state.hits.len() - 1;
            }
        }
        Accept => return Action::Accept,
        Abort => return Action::Cancel,
        BackwardChar => state.move_cursor_in_query(-1),
        ForwardChar => state.move_cursor_in_query(1),
        BeginningOfLine => state.cursor_to_start(),
        EndOfLine => state.cursor_to_end(),
        BackwardDeleteChar => state.delete_before(),
        DeleteChar => state.delete_after(),
        DeleteCharOrAbort => {
            if state.query.is_empty() {
                return Action::Cancel;
            }
            state.delete_after();
        }
        BackwardKillWord => state.delete_word_before(),
        ClearQuery => state.clear_query(),
        SelfInsert(c) => state.insert_char(*c),
        Toggle => state.toggle_mark(),
        ToggleUp => {
            state.toggle_mark();
            state.move_cursor(-1);
        }
        ToggleDown => {
            state.toggle_mark();
            state.move_cursor(1);
        }
        SelectAll => {
            if state.multi {
                let candidates: Vec<usize> =
                    state.hits.iter().map(|h| h.line_idx).collect();
                for idx in candidates {
                    if !state.marks.iter().any(|&m| m == idx) {
                        state.marks.push(idx);
                    }
                }
            }
        }
        DeselectAll => {
            if state.multi {
                state.marks.clear();
            }
        }
        Ignore => {}
        PreviousHistory => state.previous_history(),
        NextHistory => state.next_history(),
        Suspend => return Action::Suspend,
        EnableSearch => {
            if state.search_disabled {
                state.search_disabled = false;
                state.refresh_hits();
            }
        }
        DisableSearch => {
            if !state.search_disabled {
                state.search_disabled = true;
                state.refresh_hits();
            }
        }
        ToggleSearch => {
            state.search_disabled = !state.search_disabled;
            state.refresh_hits();
        }
        ToggleSort => {
            state.sort_disabled = !state.sort_disabled;
            state.refresh_hits();
        }
    }
    Action::Continue
}

fn render<W: Write>(out: &mut W, state: &mut State, top: u16) -> io::Result<()> {
    let total = state.inputs.len();
    let matched = state.hits.len();

    let geom = compute_geom(state, top)?;

    // If a border is configured, draw the box first; everything else
    // renders inside it.
    if !matches!(state.border, BorderStyle::None) {
        draw_border(out, state, &geom)?;
    }

    // Refresh the preview cache for the current cursor item.
    refresh_preview(state);

    // Render the preview pane (if any) before computing list rows so
    // any errors short-circuit before we touch the list.
    if state.preview_cmd.is_some() {
        render_preview(out, state, &geom)?;
    }

    // Reserve rows inside the LIST area: 1 for prompt, 1 for status
    // if visible, header_lines.len() for header.
    let header_rows = state.header_lines.len();
    let status_visible = matches!(state.info, InfoMode::Default);
    let status_rows = if status_visible { 1 } else { 0 };
    // Each item occupies (1 + gap) rows; the trailing gap of the last
    // visible item doesn't count.
    let row_stride = 1usize + state.gap as usize;
    let raw_list_rows = (geom.list_height as usize)
        .saturating_sub(1) // prompt
        .saturating_sub(status_rows)
        .saturating_sub(header_rows);
    // Number of *items* that fit, accounting for gap between them.
    let list_items_capacity = if row_stride == 0 {
        raw_list_rows
    } else {
        (raw_list_rows + state.gap as usize) / row_stride
    };
    // Number of rows actually consumed by those items (no trailing gap).
    let list_rows = if list_items_capacity == 0 {
        0
    } else {
        list_items_capacity * row_stride - state.gap as usize
    };

    // Slot row indices *within the inner area* (0..geom.inner_height).
    let (list_start, status_row, prompt_row, header_start) = if state.reverse {
        let mut row = 0u16;
        let prompt_row = row; row += 1;
        let status_row = if status_visible { let r = row; row += 1; r } else { u16::MAX };
        let header_start = row; row += header_rows as u16;
        let list_start = row;
        (list_start, status_row, prompt_row, header_start)
    } else {
        let list_start = 0u16;
        let header_start = list_rows as u16;
        let status_row = if status_visible {
            (list_rows + header_rows) as u16
        } else {
            u16::MAX
        };
        let prompt_row = (list_rows + header_rows + status_rows) as u16;
        (list_start, status_row, prompt_row, header_start)
    };

    // Helper to translate list-relative coords into terminal coords.
    // (For everything below, `inner_*` becomes `list_*` so the preview
    // pane area is left untouched.)
    let row_at = |list_row: u16| geom.list_top + list_row;
    let inner_left = geom.list_left;
    let pane_w = geom.list_width;

    let first = if state.cursor >= list_items_capacity {
        state.cursor + 1 - list_items_capacity
    } else {
        0
    };

    // Pointer + marker glyphs respect --no-unicode (they're already
    // ASCII for now, but reserved for future Unicode markers).
    let pointer_glyph = if state.no_unicode { '>' } else { '>' };
    let marker_glyph = if state.no_unicode { '*' } else { '*' };

    // List items, with `gap` blank rows between each pair.
    for slot in 0..list_items_capacity {
        let inner_row = list_start + (slot * row_stride) as u16;
        clear_row(out, inner_left, row_at(inner_row), pane_w)?;
        let item_idx = first + slot;
        let Some(hit) = state.hits.get(item_idx) else { continue };
        let cursor_here = item_idx == state.cursor;
        let marked = state.is_marked(hit.line_idx);

        // --highlight-line reverses the entire row (under the glyphs
        // and the line text); the per-rune highlight still wins on
        // matched chars because we change foreground inside the reverse.
        if cursor_here && state.highlight_line {
            out.queue(SetAttribute(Attribute::Reverse))?;
        }

        if cursor_here {
            out.queue(SetForegroundColor(state.theme.pointer))?;
            out.queue(Print(pointer_glyph))?;
            out.queue(ResetColor)?;
            // Re-arm reverse after ResetColor cleared it.
            if state.highlight_line {
                out.queue(SetAttribute(Attribute::Reverse))?;
            }
        } else {
            out.queue(Print(' '))?;
        }
        out.queue(Print(' '))?;
        if marked {
            out.queue(SetForegroundColor(state.theme.marker))?;
            out.queue(Print(marker_glyph))?;
            out.queue(ResetColor)?;
            if cursor_here && state.highlight_line {
                out.queue(SetAttribute(Attribute::Reverse))?;
            }
        } else {
            out.queue(Print(' '))?;
        }
        out.queue(Print(' '))?;
        // Without --highlight-line we still reverse just the line text
        // for the cursor row (legacy behaviour).
        if cursor_here && !state.highlight_line {
            out.queue(SetAttribute(Attribute::Reverse))?;
        }
        let projected = !state.displays.is_empty();
        let line = if projected {
            &state.displays[hit.line_idx]
        } else {
            &state.inputs[hit.line_idx]
        };
        let decs = if projected {
            None
        } else {
            state.decorations.get(hit.line_idx).map(|v| v.as_slice())
        };
        // Tab expansion changes column positions, so when the line
        // contains tabs we conservatively drop the per-rune highlight
        // (the matcher's positions point into the un-expanded line).
        let has_tab = line.contains('\t');
        let positions = if projected || has_tab { None } else { hit.positions.as_deref() };
        // Expand tabs first, then truncate. Available width =
        // inner_width minus the 4 columns we already used for "> * ".
        let visible_cols = (pane_w as usize).saturating_sub(4);
        let expanded;
        let line_for_render: &str = if has_tab {
            expanded = expand_tabs(line, state.tabstop, 0);
            &expanded
        } else {
            line
        };
        let (line_to_render, kept_runes) =
            truncate_to_width(line_for_render, visible_cols, &state.ellipsis);
        // Drop any positions that fell off the right edge — otherwise
        // they'd land on the ellipsis chars and highlight them.
        let trimmed_positions: Option<Vec<usize>> =
            positions.map(|p| p.iter().copied().filter(|i| *i < kept_runes).collect());
        let hl = if cursor_here { state.theme.hl_plus } else { state.theme.hl };
        write_with_positions(
            out,
            &line_to_render,
            trimmed_positions.as_deref(),
            hl,
            decs,
            state.no_bold,
        )?;
        if cursor_here || state.highlight_line {
            out.queue(SetAttribute(Attribute::Reset))?;
            if decs.is_some() {
                out.queue(Print("\x1b[0m"))?;
            }
        }
    }

    // Header lines.
    for (i, hline) in state.header_lines.iter().enumerate() {
        clear_row(out, inner_left, row_at(header_start + i as u16), pane_w)?;
        out.queue(SetForegroundColor(state.theme.header))?;
        out.queue(Print(hline))?;
        out.queue(ResetColor)?;
    }

    // Status line — skip when hidden; rendered inline at the prompt
    // when InfoMode::Inline.
    let mark_suffix = if state.multi && !state.marks.is_empty() {
        format!(" ({} marked)", state.marks.len())
    } else {
        String::new()
    };
    let status_text = format!("{}/{}{}", matched, total, mark_suffix);
    if status_row != u16::MAX {
        clear_row(out, inner_left, row_at(status_row), pane_w)?;
        out.queue(SetForegroundColor(state.theme.info))?;
        out.queue(Print(format!("  {status_text}")))?;
        out.queue(ResetColor)?;
    }

    // Prompt.
    clear_row(out, inner_left, row_at(prompt_row), pane_w)?;
    out.queue(SetForegroundColor(state.theme.prompt))?;
    out.queue(Print(&state.prompt))?;
    out.queue(ResetColor)?;
    out.queue(SetForegroundColor(state.theme.query))?;
    out.queue(Print(&state.query))?;
    out.queue(ResetColor)?;
    // InfoMode::Inline appends the count after the query.
    if matches!(state.info, InfoMode::Inline) {
        out.queue(Print("  "))?;
        out.queue(SetForegroundColor(state.theme.info))?;
        out.queue(Print(&status_text))?;
        out.queue(ResetColor)?;
    }
    // Park the terminal cursor at the logical cursor position. We
    // measure in display columns (via `unicode_width`) so wide chars
    // — emoji, CJK — land the cursor where the user would expect.
    let prompt_cols = display_width(&state.prompt);
    let query_prefix_cols = display_width_prefix(&state.query, state.cursor_pos);
    let cursor_col = inner_left as usize + prompt_cols + query_prefix_cols;
    out.queue(cursor::MoveTo(cursor_col as u16, row_at(prompt_row)))?;
    out.queue(cursor::Show)?;

    // Snapshot the list viewport so mouse handlers can map row → item.
    state.last_list_view = ListView {
        top_row: row_at(list_start),
        items: list_items_capacity,
        first,
        stride: row_stride,
    };
    Ok(())
}

/// Expand `\t` characters in `s` to spaces, padding to the next
/// multiple of `tabstop` display columns. `start_col` is the column
/// where the rendered string begins (so a tab at position 0 with
/// tabstop 8 produces 8 spaces, but with start_col=4 it produces 4).
fn expand_tabs(s: &str, tabstop: u16, start_col: usize) -> String {
    if tabstop == 0 || !s.contains('\t') {
        return s.to_string();
    }
    let ts = tabstop as usize;
    let mut out = String::with_capacity(s.len());
    let mut col = start_col;
    for c in s.chars() {
        if c == '\t' {
            let next = ((col / ts) + 1) * ts;
            let n = next - col;
            for _ in 0..n {
                out.push(' ');
            }
            col = next;
        } else {
            let w = c.width().unwrap_or(0);
            out.push(c);
            col += w;
        }
    }
    out
}

/// Truncate `s` so its display width is at most `cols`, appending
/// `ellipsis` if anything was dropped. Returns `(out, kept_runes)`
/// where `kept_runes` is the number of *original* runes that survived
/// (so callers can drop match-position highlights that fell off the
/// right edge — otherwise they'd land on the ellipsis).
fn truncate_to_width(s: &str, cols: usize, ellipsis: &str) -> (String, usize) {
    let total = display_width(s);
    if total <= cols {
        return (s.to_string(), s.chars().count());
    }
    let ellipsis_w = display_width(ellipsis);
    if cols <= ellipsis_w {
        return (ellipsis[..ellipsis.len().min(cols)].to_string(), 0);
    }
    let target = cols - ellipsis_w;
    let mut acc = 0usize;
    let mut out = String::new();
    let mut kept = 0usize;
    for c in s.chars() {
        let w = c.width().unwrap_or(0);
        if acc + w > target {
            break;
        }
        acc += w;
        out.push(c);
        kept += 1;
    }
    out.push_str(ellipsis);
    (out, kept)
}

/// Emit `line`, highlighting the rune indices in `positions` with the
/// theme's `hl` color and (when present) interleaving the input's own
/// SGR `decorations` between visible runes. `no_bold` drops the bold
/// attribute when applying highlight.
fn write_with_positions<W: Write>(
    out: &mut W,
    line: &str,
    positions: Option<&[usize]>,
    hl_color: Color,
    decorations: Option<&[(usize, String)]>,
    no_bold: bool,
) -> io::Result<()> {
    // Quick path: no positions, no decorations — just dump the string.
    if positions.is_none() && decorations.map_or(true, |d| d.is_empty()) {
        out.queue(Print(line))?;
        return Ok(());
    }
    let mut sorted: Vec<usize> = positions.map(|p| p.to_vec()).unwrap_or_default();
    sorted.sort_unstable();
    sorted.dedup();

    let mut next_pos = 0usize;
    let mut next_dec = 0usize;
    let decs = decorations.unwrap_or(&[]);
    let mut highlighting = false;

    for (idx, ch) in line.chars().enumerate() {
        // Replay any decorations whose offset == idx.
        while next_dec < decs.len() && decs[next_dec].0 == idx {
            // If we're currently highlighting, the input SGR will
            // override our colors; that's fine — re-enter the highlight
            // after by toggling `highlighting` so the next rune resets.
            out.queue(Print(&decs[next_dec].1))?;
            next_dec += 1;
        }

        let want = sorted.get(next_pos).copied() == Some(idx);
        if want && !highlighting {
            out.queue(SetForegroundColor(hl_color))?;
            if !no_bold {
                out.queue(SetAttribute(Attribute::Bold))?;
            }
            highlighting = true;
        } else if !want && highlighting {
            if !no_bold {
                out.queue(SetAttribute(Attribute::NormalIntensity))?;
            }
            out.queue(ResetColor)?;
            highlighting = false;
        }
        let mut buf = [0u8; 4];
        out.queue(Print(ch.encode_utf8(&mut buf).to_string()))?;
        if want {
            next_pos += 1;
        }
    }
    // Trailing decorations (e.g. final reset after the last rune).
    while next_dec < decs.len() {
        out.queue(Print(&decs[next_dec].1))?;
        next_dec += 1;
    }
    if highlighting {
        if !no_bold {
            out.queue(SetAttribute(Attribute::NormalIntensity))?;
        }
        out.queue(ResetColor)?;
    }
    Ok(())
}

/// Translate a mouse event into a state mutation. Returns `None` if
/// the event isn't actionable.
fn handle_mouse(state: &mut State, m: MouseEvent) -> Option<Action> {
    match m.kind {
        MouseEventKind::ScrollUp => {
            state.move_cursor(-1);
            Some(Action::Continue)
        }
        MouseEventKind::ScrollDown => {
            state.move_cursor(1);
            Some(Action::Continue)
        }
        MouseEventKind::Down(MouseButton::Left) => {
            // Map the click row to a list item using the snapshot
            // recorded by the last render pass.
            let view = state.last_list_view;
            if view.stride == 0 || m.row < view.top_row {
                return Some(Action::Continue);
            }
            let row_off = (m.row - view.top_row) as usize;
            let slot = row_off / view.stride;
            if slot >= view.items {
                return Some(Action::Continue);
            }
            let item_idx = view.first + slot;
            if item_idx < state.hits.len() {
                state.cursor = item_idx;
            }
            Some(Action::Continue)
        }
        _ => None,
    }
}

/// Async preview state. The worker thread appends to `buffer` while
/// the render loop snapshots it; cursor moves kill the `child` and
/// spawn a new pair.
#[derive(Default)]
struct AsyncPreview {
    /// Which `line_idx` the current child is running for. `None`
    /// means no preview is in flight (e.g. empty result list).
    for_idx: Option<usize>,
    /// Output captured so far. Wrapped in `Arc<Mutex<…>>` so the
    /// worker thread can append while render reads.
    buffer: std::sync::Arc<std::sync::Mutex<String>>,
    /// Child handle so we can `.kill()` it on cursor move. Dropped
    /// (and the kernel reaps) when superseded.
    child: Option<std::process::Child>,
}

/// Re-arm the preview if the cursor has moved to a new line. Kills
/// the prior child and spawns a fresh one in a worker thread; the
/// thread streams the child's stdout into `state.preview.buffer` so
/// the render loop can show partial output as it arrives.
fn refresh_preview(state: &mut State) {
    let Some(template) = state.preview_cmd.as_deref() else { return };
    if state.hits.is_empty() {
        // Tear down any in-flight preview.
        if let Some(mut child) = state.preview.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        state.preview = AsyncPreview::default();
        return;
    }
    let line_idx = state.hits[state.cursor].line_idx;
    if state.preview.for_idx == Some(line_idx) {
        return; // worker for this idx is already running / done.
    }

    // Kill the prior worker's child. Reading from a dead pipe will
    // EOF and the worker thread will exit on its own.
    if let Some(mut child) = state.preview.child.take() {
        let _ = child.kill();
        let _ = child.wait();
    }

    let item = state.inputs[line_idx].clone();
    let cmd = template.replace("{}", &shell_quote(&item));
    let buffer = std::sync::Arc::new(std::sync::Mutex::new(String::new()));

    use std::process::{Command, Stdio};
    let spawn = Command::new("sh")
        .arg("-c")
        .arg(&cmd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();

    let mut child = match spawn {
        Ok(c) => c,
        Err(e) => {
            *buffer.lock().unwrap() = format!("[preview error: {e}]");
            state.preview = AsyncPreview {
                for_idx: Some(line_idx),
                buffer,
                child: None,
            };
            return;
        }
    };

    if let Some(stdout) = child.stdout.take() {
        let buffer_w = buffer.clone();
        std::thread::spawn(move || {
            use std::io::Read;
            let mut reader = std::io::BufReader::new(stdout);
            let mut buf = [0u8; 4096];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) => return,
                    Ok(n) => {
                        let chunk = String::from_utf8_lossy(&buf[..n]);
                        let mut g = buffer_w.lock().unwrap();
                        g.push_str(&chunk);
                    }
                    Err(_) => return,
                }
            }
        });
    }

    state.preview = AsyncPreview {
        for_idx: Some(line_idx),
        buffer,
        child: Some(child),
    };
}

/// POSIX-style single-quote escape, what fzf uses for `{}` substitution.
fn shell_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('\'');
    for c in s.chars() {
        if c == '\'' {
            // End the quoted run, emit an escaped quote, restart.
            out.push_str("'\\''");
        } else {
            out.push(c);
        }
    }
    out.push('\'');
    out
}

/// Render the cached preview output into the preview pane. Each line
/// of the captured stdout becomes one row, truncated to fit the pane
/// width and ANSI-passthrough preserved.
fn render_preview<W: Write>(out: &mut W, state: &State, geom: &Geom) -> io::Result<()> {
    if geom.preview_width == 0 || geom.preview_height == 0 {
        return Ok(());
    }
    // Draw the separator first (a single column or row between list
    // and preview). Use the theme's border colour.
    out.queue(SetForegroundColor(state.theme.border))?;
    match state.preview_window.placement {
        PreviewPlacement::Right => {
            for r in geom.preview_top..(geom.preview_top + geom.preview_height) {
                out.queue(cursor::MoveTo(geom.preview_left - 1, r))?;
                out.queue(Print('│'))?;
            }
        }
        PreviewPlacement::Left => {
            for r in geom.preview_top..(geom.preview_top + geom.preview_height) {
                out.queue(cursor::MoveTo(geom.preview_left + geom.preview_width, r))?;
                out.queue(Print('│'))?;
            }
        }
        PreviewPlacement::Up => {
            out.queue(cursor::MoveTo(geom.preview_left, geom.preview_top + geom.preview_height))?;
            for _ in 0..geom.preview_width {
                out.queue(Print('─'))?;
            }
        }
        PreviewPlacement::Down => {
            out.queue(cursor::MoveTo(geom.preview_left, geom.preview_top - 1))?;
            for _ in 0..geom.preview_width {
                out.queue(Print('─'))?;
            }
        }
    }
    out.queue(ResetColor)?;

    // Body. Snapshot the worker's buffer (cheap clone of String) and
    // dump it line-by-line. Workers append while we read; locking
    // briefly avoids holding the mutex across the render writes.
    let body = state.preview.buffer.lock().unwrap().clone();
    for (i, line) in body.split('\n').enumerate() {
        if i as u16 >= geom.preview_height {
            break;
        }
        let row = geom.preview_top + i as u16;
        clear_row(out, geom.preview_left, row, geom.preview_width)?;
        // crossterm's Print sends bytes verbatim — ANSI in `line`
        // passes through. We don't truncate inside SGR runs, so very
        // wide lines may bleed past the pane on the right; acceptable
        // for v1, refine later.
        out.queue(Print(line))?;
        // Trailing reset so input ANSI doesn't leak into the next row.
        out.queue(Print("\x1b[0m"))?;
    }
    Ok(())
}

/// Tear down the TUI's terminal customisations, raise SIGTSTP so
/// the kernel suspends us, and rebuild the customisations on resume.
/// Mirrors what most readline programs do for Ctrl-Z.
fn suspend_to_shell<W: Write>(
    tty: &mut W,
    had_mouse: bool,
    top: u16,
    height: u16,
) -> io::Result<()> {
    cleanup(tty, top, height)?;
    if had_mouse {
        let _ = tty.execute(DisableMouseCapture);
    }
    terminal::disable_raw_mode()?;
    tty.queue(cursor::Show)?;
    tty.flush()?;

    // Hand control back to the shell. The kernel suspends us until a
    // SIGCONT (typically `fg`) wakes us up.
    unsafe {
        libc::raise(libc::SIGTSTP);
    }

    // Resumed. Re-arm everything in the same order `run` did.
    terminal::enable_raw_mode()?;
    if had_mouse {
        tty.execute(EnableMouseCapture)?;
    }
    tty.queue(terminal::ScrollUp(height))?;
    tty.flush()?;
    Ok(())
}

/// Top row of the TUI pane (so it sits flush against the bottom of
/// the terminal). Recomputed on resize so the pane stays anchored.
fn compute_top(height: u16) -> io::Result<u16> {
    let (_, rows) = terminal::size()?;
    Ok(rows.saturating_sub(height))
}

/// Resolved layout rectangles for one render pass.
struct Geom {
    /// Outer pane (after applying margin) — where the border is drawn.
    pane_top: u16,
    pane_left: u16,
    pane_width: u16,
    pane_height: u16,
    /// List sub-rect within the inner area. When no preview is
    /// configured this equals the inner area.
    list_top: u16,
    list_left: u16,
    list_width: u16,
    list_height: u16,
    /// Preview sub-rect; zero-sized when no preview is configured.
    preview_top: u16,
    preview_left: u16,
    preview_width: u16,
    preview_height: u16,
}

fn compute_geom(state: &State, top: u16) -> io::Result<Geom> {
    let (cols, _) = terminal::size()?;
    let m = state.margin;
    let pane_top = top.saturating_add(m.top);
    let pane_left = m.left;
    let pane_width = cols.saturating_sub(m.left).saturating_sub(m.right);
    let pane_height = state.height.saturating_sub(m.top).saturating_sub(m.bottom);

    let border_inset = state.border.rows();
    let p = state.padding;
    let inner_top = pane_top + border_inset + p.top;
    let inner_left = pane_left + border_inset + p.left;
    let inner_width = pane_width
        .saturating_sub(border_inset * 2)
        .saturating_sub(p.left)
        .saturating_sub(p.right);
    let inner_height = pane_height
        .saturating_sub(border_inset * 2)
        .saturating_sub(p.top)
        .saturating_sub(p.bottom);
    // Split the inner area for the preview pane.
    let (list_top, list_left, list_width, list_height,
         preview_top, preview_left, preview_width, preview_height) =
        if state.preview_cmd.is_some() {
            split_for_preview(
                inner_top, inner_left, inner_width, inner_height,
                state.preview_window,
            )
        } else {
            (inner_top, inner_left, inner_width, inner_height, 0, 0, 0, 0)
        };

    Ok(Geom {
        pane_top,
        pane_left,
        pane_width,
        pane_height,
        list_top,
        list_left,
        list_width,
        list_height,
        preview_top,
        preview_left,
        preview_width,
        preview_height,
    })
}

/// Split a rectangle for the preview pane. Returns
/// `(list_top, list_left, list_w, list_h, preview_top, preview_left,
/// preview_w, preview_h)`. Reserves one separator row/column.
fn split_for_preview(
    top: u16, left: u16, w: u16, h: u16, win: PreviewWindow,
) -> (u16, u16, u16, u16, u16, u16, u16, u16) {
    let along_horizontal = matches!(
        win.placement,
        PreviewPlacement::Right | PreviewPlacement::Left
    );
    let total = if along_horizontal { w } else { h };
    let preview = match win.size {
        PreviewSize::Percent(p) => (total as u32 * p as u32 / 100) as u16,
        PreviewSize::Cells(n) => n.min(total.saturating_sub(1)),
    }
    .max(1)
    .min(total.saturating_sub(1));
    let list_main = total.saturating_sub(preview).saturating_sub(1); // 1 for separator

    match win.placement {
        PreviewPlacement::Right => (
            top, left, list_main, h,
            top, left + list_main + 1, preview, h,
        ),
        PreviewPlacement::Left => (
            top, left + preview + 1, list_main, h,
            top, left, preview, h,
        ),
        PreviewPlacement::Down => (
            top, left, w, list_main,
            top + list_main + 1, left, w, preview,
        ),
        PreviewPlacement::Up => (
            top + preview + 1, left, w, list_main,
            top, left, w, preview,
        ),
    }
}

/// Clear `width` columns at `(col, row)` and leave the cursor parked
/// at `(col, row)`. We can't use `Clear(CurrentLine)` once we have
/// margins or borders since it would erase content outside the pane.
fn clear_row<W: Write>(out: &mut W, col: u16, row: u16, width: u16) -> io::Result<()> {
    out.queue(cursor::MoveTo(col, row))?;
    out.queue(Print(" ".repeat(width as usize)))?;
    out.queue(cursor::MoveTo(col, row))?;
    Ok(())
}

/// Draw the border box around the pane area.
fn draw_border<W: Write>(out: &mut W, state: &State, geom: &Geom) -> io::Result<()> {
    let Some([tl, t, tr, v, bl, b, br]) = state.border.glyphs() else {
        return Ok(());
    };
    let right = geom.pane_left + geom.pane_width.saturating_sub(1);
    let bottom = geom.pane_top + geom.pane_height.saturating_sub(1);

    out.queue(SetForegroundColor(state.theme.border))?;

    // Top border (with optional centered label).
    out.queue(cursor::MoveTo(geom.pane_left, geom.pane_top))?;
    out.queue(Print(tl))?;
    let inside_w = geom.pane_width.saturating_sub(2) as usize;
    let label = &state.border_label;
    if !label.is_empty() && display_width(label) + 2 <= inside_w {
        let lw = display_width(label);
        let left_pad = (inside_w.saturating_sub(lw + 2)) / 2;
        for _ in 0..left_pad { out.queue(Print(t))?; }
        out.queue(Print(' '))?;
        out.queue(Print(label))?;
        out.queue(Print(' '))?;
        let right_pad = inside_w.saturating_sub(left_pad + lw + 2);
        for _ in 0..right_pad { out.queue(Print(t))?; }
    } else {
        for _ in 0..inside_w { out.queue(Print(t))?; }
    }
    out.queue(Print(tr))?;

    // Side borders.
    for r in (geom.pane_top + 1)..bottom {
        out.queue(cursor::MoveTo(geom.pane_left, r))?;
        out.queue(Print(v))?;
        out.queue(cursor::MoveTo(right, r))?;
        out.queue(Print(v))?;
    }

    // Bottom border.
    out.queue(cursor::MoveTo(geom.pane_left, bottom))?;
    out.queue(Print(bl))?;
    for _ in 0..inside_w { out.queue(Print(b))?; }
    out.queue(Print(br))?;
    out.queue(ResetColor)?;
    Ok(())
}

fn cleanup<W: Write>(out: &mut W, top: u16, height: u16) -> io::Result<()> {
    for row in 0..height {
        out.queue(cursor::MoveTo(0, top + row))?;
        out.queue(Clear(ClearType::CurrentLine))?;
    }
    out.queue(cursor::MoveTo(0, top))?;
    out.queue(cursor::Show)?;
    out.flush()
}

// ---------------------------------------------------------------------------
// TTY plumbing
// ---------------------------------------------------------------------------

/// Open a writable handle to the controlling TTY. We avoid stdout
/// because the user pipes input in on stdin, and we want the result of
/// the selection on stdout.
fn open_tty_writer() -> io::Result<std::fs::File> {
    std::fs::OpenOptions::new()
        .write(true)
        .read(true)
        .open("/dev/tty")
}

/// RAII wrapper that puts the terminal into raw mode and restores it
/// on drop, even if a panic propagates through the loop.
struct RawGuard;

impl RawGuard {
    fn enter() -> io::Result<Self> {
        terminal::enable_raw_mode()?;
        Ok(Self)
    }
}

impl Drop for RawGuard {
    fn drop(&mut self) {
        let _ = terminal::disable_raw_mode();
    }
}

/// RAII wrapper for the terminal window title (OSC 0). On enter we
/// set the title to `name`; on drop we clear it. There's no portable
/// way to query and restore the prior title, so "clear" is the best
/// we can do — most terminals will fall back to their default
/// (e.g. the shell process name).
struct TitleGuard;

impl TitleGuard {
    fn set<W: Write>(out: &mut W, name: &str) -> io::Result<Self> {
        write!(out, "\x1b]0;{name}\x07")?;
        out.flush()?;
        Ok(Self)
    }
}

impl Drop for TitleGuard {
    fn drop(&mut self) {
        let _ = std::io::stderr().write_all(b"\x1b]0;\x07");
    }
}

/// RAII wrapper for mouse capture. Disable on drop so the terminal
/// stops swallowing pointer events when we exit.
struct MouseGuard;

impl MouseGuard {
    fn enter<W: Write>(out: &mut W) -> io::Result<Self> {
        out.execute(EnableMouseCapture)?;
        Ok(Self)
    }
}

impl Drop for MouseGuard {
    fn drop(&mut self) {
        // Best effort — write directly to stderr so we don't depend on
        // the original handle still being open.
        let _ = std::io::stderr().execute(DisableMouseCapture);
    }
}
