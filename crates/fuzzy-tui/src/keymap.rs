//! Key-binding vocabulary and parser for `--bind`.
//!
//! Mirrors a focused subset of fzf's bind grammar:
//!
//! ```text
//!   --bind 'ctrl-a:beginning-of-line,ctrl-e:end-of-line,tab:toggle+down'
//!         <-- key   :  action[ + action ][ , <key>:... ]
//! ```
//!
//! Key spec grammar (case-insensitive):
//!
//! - Modifiers: `ctrl-`, `alt-`, `shift-` (combinable: `ctrl-shift-x`).
//! - Named keys: `enter`, `esc`, `tab`, `btab` (or `shift-tab`),
//!   `backspace`, `delete`, `up`, `down`, `left`, `right`, `home`,
//!   `end`, `page-up`, `page-down`, `space`.
//! - A single character: `a`, `Z`, `?`. Bare uppercase is treated as
//!   `shift-<lower>`.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// A single user action the TUI knows how to perform.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyAction {
    // Cursor movement (in the result list).
    Up,
    Down,
    PageUp,
    PageDown,
    First,
    Last,
    // Acceptance / cancellation.
    Accept,
    Abort,
    // Query buffer editing.
    BackwardChar,
    ForwardChar,
    BeginningOfLine,
    EndOfLine,
    BackwardDeleteChar,
    DeleteChar,
    /// Ctrl-D semantics: delete-forward when the query has content,
    /// abort when empty.
    DeleteCharOrAbort,
    BackwardKillWord,
    ClearQuery,
    /// Append a literal character to the query.
    SelfInsert(char),
    // Multi-select.
    Toggle,
    ToggleUp,
    ToggleDown,
    /// Mark every visible (i.e. matching the current query) item.
    /// Locked marks are unaffected; they were already on.
    SelectAll,
    /// Clear every Tab-mark, leaving locked marks alone — equivalent
    /// to "reset to the picker's initial state".
    DeselectAll,
    /// Toggle every visible item: marked items become unmarked,
    /// unmarked become marked. Locked marks aren't touched.
    InvertMarks,
    /// No-op — useful for masking a binding (e.g. `--bind ctrl-c:ignore`).
    Ignore,
    /// Walk one entry back in the persistent query history.
    PreviousHistory,
    /// Walk one entry forward (eventually restoring the live query).
    NextHistory,
    /// Suspend the process (raise SIGTSTP) — leaves raw mode + mouse
    /// capture cleanly first, re-enters them on resume.
    Suspend,
    /// Turn matching ON (every input is "matched" while it's off).
    EnableSearch,
    /// Turn matching OFF.
    DisableSearch,
    /// Flip the search-enabled bit.
    ToggleSearch,
    /// Flip whether results are sorted by score or kept in input order.
    ToggleSort,
}

/// A normalised key. We canonicalise so equivalent crossterm
/// `KeyEvent`s map to the same `Key` (e.g. uppercase chars carry the
/// SHIFT modifier so they collide with `shift-<lower>`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Key {
    pub code: KeyCode,
    pub mods: KeyModifiers,
}

impl Key {
    pub fn new(code: KeyCode, mods: KeyModifiers) -> Self {
        Self::from_event(KeyEvent::new(code, mods))
    }

    /// Build a Key from a crossterm event, applying the canonical
    /// shift-on-uppercase normalization.
    pub fn from_event(ev: KeyEvent) -> Self {
        let mut code = ev.code;
        let mut mods = ev.modifiers;
        if let KeyCode::Char(c) = code {
            if c.is_ascii_uppercase() {
                mods |= KeyModifiers::SHIFT;
                code = KeyCode::Char(c.to_ascii_lowercase());
            }
        }
        // Strip irrelevant high bits crossterm sometimes leaves on
        // (e.g. KEYPAD, hyper) so map lookups don't miss.
        let allowed = KeyModifiers::CONTROL | KeyModifiers::SHIFT | KeyModifiers::ALT;
        mods &= allowed;
        Self { code, mods }
    }
}

/// Render a key in the canonical `[mod-]*name` form fzf uses on
/// `--expect` output. Inverse of `parse_key` for representable keys.
pub fn format_key(key: &Key) -> String {
    let mut s = String::new();
    if key.mods.contains(KeyModifiers::CONTROL) {
        s.push_str("ctrl-");
    }
    if key.mods.contains(KeyModifiers::ALT) {
        s.push_str("alt-");
    }
    if key.mods.contains(KeyModifiers::SHIFT) {
        s.push_str("shift-");
    }
    let name = match key.code {
        KeyCode::Enter => "enter".to_string(),
        KeyCode::Esc => "esc".to_string(),
        KeyCode::Tab => "tab".to_string(),
        KeyCode::BackTab => return format!("{}shift-tab", s),
        KeyCode::Backspace => "backspace".to_string(),
        KeyCode::Delete => "delete".to_string(),
        KeyCode::Up => "up".to_string(),
        KeyCode::Down => "down".to_string(),
        KeyCode::Left => "left".to_string(),
        KeyCode::Right => "right".to_string(),
        KeyCode::Home => "home".to_string(),
        KeyCode::End => "end".to_string(),
        KeyCode::PageUp => "page-up".to_string(),
        KeyCode::PageDown => "page-down".to_string(),
        KeyCode::Char(' ') => "space".to_string(),
        KeyCode::Char(c) => c.to_string(),
        other => format!("{other:?}").to_lowercase(),
    };
    s.push_str(&name);
    s
}

/// Case-insensitive (ASCII) `str::strip_prefix`. Avoids allocating
/// a lowercased copy of the input just to compare prefixes.
fn strip_prefix_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    s.get(..prefix.len())
        .filter(|head| head.eq_ignore_ascii_case(prefix))
        .map(|_| &s[prefix.len()..])
}

/// Parse a single key spec like `ctrl-a` or `shift-tab`. Returns
/// `None` if the spec is malformed.
pub fn parse_key(spec: &str) -> Option<Key> {
    // Strip the modifier prefixes case-insensitively but keep the
    // original casing of the trailing key name. We need the original
    // casing because a bare uppercase ASCII char (e.g. `X`) carries
    // an implicit SHIFT modifier — terminals deliver Shift-X as
    // `(Char('x'), SHIFT)`, so a binding written as `X` must register
    // with SHIFT or it silently never fires.
    let mut rest = spec.trim();
    let mut mods = KeyModifiers::NONE;
    // (prefix, modifier-bit) table — keeps the magic numbers out of
    // the slice indexing and lets us check case-insensitively in one
    // place instead of allocating a lowercased copy per iteration.
    const PREFIXES: &[(&str, KeyModifiers)] = &[
        ("ctrl-", KeyModifiers::CONTROL),
        ("alt-", KeyModifiers::ALT),
        ("shift-", KeyModifiers::SHIFT),
    ];
    'outer: loop {
        for (prefix, bit) in PREFIXES {
            if let Some(stripped) = strip_prefix_ci(rest, prefix) {
                mods |= *bit;
                rest = stripped;
                continue 'outer;
            }
        }
        break;
    }
    // Single uppercase ASCII char carries an implicit SHIFT modifier
    // to match what terminals actually emit for that keypress.
    if rest.chars().count() == 1 {
        if let Some(c) = rest.chars().next() {
            if c.is_ascii_uppercase() {
                mods |= KeyModifiers::SHIFT;
            }
        }
    }
    // Lowercase for the rest of the matching so name comparisons and
    // the single-char `KeyCode::Char` payload agree with crossterm.
    let lower = rest.to_ascii_lowercase();
    let rest = lower.as_str();
    // Special case: terminals send Shift-Tab as a distinct keycode
    // (BackTab) rather than Tab + SHIFT modifier. Normalise here so
    // user bindings of `shift-tab` collide with the event we receive.
    if rest == "tab" && mods.contains(KeyModifiers::SHIFT) {
        return Some(Key::new(KeyCode::BackTab, mods - KeyModifiers::SHIFT));
    }
    let code = match rest {
        "enter" | "return" | "ret" => KeyCode::Enter,
        "esc" | "escape" => KeyCode::Esc,
        "tab" => KeyCode::Tab,
        "btab" | "back-tab" | "backtab" => KeyCode::BackTab,
        "backspace" | "bspace" | "bs" => KeyCode::Backspace,
        "delete" | "del" => KeyCode::Delete,
        "up" => KeyCode::Up,
        "down" => KeyCode::Down,
        "left" => KeyCode::Left,
        "right" => KeyCode::Right,
        "home" => KeyCode::Home,
        "end" => KeyCode::End,
        "page-up" | "pgup" => KeyCode::PageUp,
        "page-down" | "pgdn" => KeyCode::PageDown,
        "space" => KeyCode::Char(' '),
        s if s.chars().count() == 1 => KeyCode::Char(s.chars().next().unwrap()),
        _ => return None,
    };
    Some(Key::new(code, mods))
}

/// Parse a single action token. Returns `None` for unknown actions
/// (caller decides whether to ignore or error).
pub fn parse_action(name: &str) -> Option<KeyAction> {
    use KeyAction::*;
    Some(match name.trim().to_ascii_lowercase().as_str() {
        "up" | "k" => Up,
        "down" | "j" => Down,
        "page-up" | "pgup" => PageUp,
        "page-down" | "pgdn" => PageDown,
        "first" | "top" => First,
        "last" | "bottom" => Last,
        "accept" => Accept,
        "abort" | "cancel" | "exit" => Abort,
        "backward-char" => BackwardChar,
        "forward-char" => ForwardChar,
        "beginning-of-line" | "bol" => BeginningOfLine,
        "end-of-line" | "eol" => EndOfLine,
        "backward-delete-char" => BackwardDeleteChar,
        "delete-char" => DeleteChar,
        "delete-char/eof" => DeleteCharOrAbort,
        "backward-kill-word" | "unix-word-rubout" => BackwardKillWord,
        "clear-query" | "unix-line-discard" => ClearQuery,
        "toggle" => Toggle,
        "toggle-up" | "toggle+up" => ToggleUp,
        "toggle-down" | "toggle+down" => ToggleDown,
        "select-all" => SelectAll,
        "deselect-all" => DeselectAll,
        "invert-marks" | "toggle-all" => InvertMarks,
        "ignore" => Ignore,
        "previous-history" | "prev-history" => PreviousHistory,
        "next-history" => NextHistory,
        "suspend" => Suspend,
        "enable-search" => EnableSearch,
        "disable-search" => DisableSearch,
        "toggle-search" => ToggleSearch,
        "toggle-sort" => ToggleSort,
        _ => return None,
    })
}

/// Parse a full `--bind` spec into `(Key, Vec<KeyAction>)` pairs.
/// Returns the first malformed binding as an `Err`.
pub fn parse_bind_spec(spec: &str) -> Result<Vec<(Key, Vec<KeyAction>)>, String> {
    let mut out = Vec::new();
    for binding in spec.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        let (key_str, actions_str) = binding
            .split_once(':')
            .ok_or_else(|| format!("missing ':' in binding {binding:?}"))?;
        let key = parse_key(key_str)
            .ok_or_else(|| format!("unknown key {key_str:?}"))?;
        let mut actions = Vec::new();
        for a in actions_str.split('+').map(str::trim).filter(|s| !s.is_empty()) {
            let act = parse_action(a)
                .ok_or_else(|| format!("unknown action {a:?}"))?;
            actions.push(act);
        }
        out.push((key, actions));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_modifier_combos() {
        let k = parse_key("ctrl-a").unwrap();
        assert_eq!(k.code, KeyCode::Char('a'));
        assert_eq!(k.mods, KeyModifiers::CONTROL);

        let k = parse_key("alt-shift-x").unwrap();
        assert_eq!(k.code, KeyCode::Char('x'));
        assert_eq!(k.mods, KeyModifiers::ALT | KeyModifiers::SHIFT);

        let k = parse_key("shift-tab").unwrap();
        assert_eq!(k.code, KeyCode::BackTab);
        // Terminals report Shift-Tab as BackTab without a SHIFT
        // modifier; the parser normalises so user bindings line up
        // with the events we actually receive.
        assert_eq!(k.mods, KeyModifiers::NONE);
    }

    #[test]
    fn uppercase_normalises_to_shift() {
        let bare_upper = Key::from_event(KeyEvent::new(KeyCode::Char('A'), KeyModifiers::NONE));
        let parsed = parse_key("shift-a").unwrap();
        assert_eq!(bare_upper, parsed);
    }

    #[test]
    fn rejects_garbage() {
        assert!(parse_key("ctrl-").is_none());
        assert!(parse_key("ctrl-foo").is_none());
        assert!(parse_action("frobnicate").is_none());
    }

    #[test]
    fn parses_bulk_mark_actions() {
        assert!(matches!(parse_action("select-all"), Some(KeyAction::SelectAll)));
        assert!(matches!(parse_action("deselect-all"), Some(KeyAction::DeselectAll)));
        assert!(matches!(parse_action("invert-marks"), Some(KeyAction::InvertMarks)));
        // Alias.
        assert!(matches!(parse_action("toggle-all"), Some(KeyAction::InvertMarks)));
    }

    #[test]
    fn parses_full_spec() {
        let v = parse_bind_spec("ctrl-a:beginning-of-line,ctrl-e:end-of-line,tab:toggle+down")
            .unwrap();
        assert_eq!(v.len(), 3);
        assert_eq!(v[0].0, parse_key("ctrl-a").unwrap());
        assert_eq!(v[0].1, vec![KeyAction::BeginningOfLine]);
        assert_eq!(v[2].1, vec![KeyAction::Toggle, KeyAction::Down]);
    }

    #[test]
    fn format_key_round_trips_common_keys() {
        let cases = [
            "ctrl-a", "alt-x", "shift-tab", "enter", "esc", "tab",
            "backspace", "delete", "up", "down", "page-up",
        ];
        for c in cases {
            let k = parse_key(c).expect(c);
            assert_eq!(format_key(&k), c, "round trip {c}");
        }
    }

    #[test]
    fn errors_are_descriptive() {
        let e = parse_bind_spec("ctrl-a:wat").unwrap_err();
        assert!(e.contains("wat"));
    }

    #[test]
    fn bare_uppercase_char_implies_shift() {
        // Regression: `parse_key("X")` used to lowercase first and
        // produce `(Char('x'), NONE)`, but the runtime event for
        // Shift-X is `(Char('x'), SHIFT)` — so a binding `X:up`
        // silently never fired.
        let parsed = parse_key("X").unwrap();
        assert_eq!(parsed.code, KeyCode::Char('x'));
        assert!(parsed.mods.contains(KeyModifiers::SHIFT));

        // Combining with explicit ctrl- prefix: `ctrl-X` is
        // Ctrl-Shift-X.
        let parsed = parse_key("ctrl-X").unwrap();
        assert_eq!(parsed.code, KeyCode::Char('x'));
        assert!(parsed.mods.contains(KeyModifiers::CONTROL));
        assert!(parsed.mods.contains(KeyModifiers::SHIFT));

        // Multi-char names like `up` aren't affected even if some
        // letter happens to be uppercase in the input.
        assert_eq!(parse_key("UP").unwrap().code, KeyCode::Up);
        assert!(!parse_key("UP").unwrap().mods.contains(KeyModifiers::SHIFT));
    }
}
