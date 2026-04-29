//! ANSI SGR-aware line splitting.
//!
//! When `--ansi` is on, each input line is parsed into a `Decorated`
//! pair: the visible characters (used for matching) and a list of
//! `(rune_index, escape_sequence)` decorations replayed verbatim when
//! the line is rendered.
//!
//! We only handle SGR-style sequences (`ESC [ … m`). Cursor moves,
//! window-title sets, and other control sequences are passed through
//! unchanged — they'd corrupt the display anyway, but at least the
//! visible-text accounting stays correct.

#[derive(Debug, Clone, Default)]
pub struct Decorated {
    /// Visible text — matcher input.
    pub visible: String,
    /// Decoration runs to emit *before* the rune at the given index.
    /// `(0, "\x1b[31m")` means "emit before the first rune of `visible`".
    pub decorations: Vec<(usize, String)>,
}

impl Decorated {
    /// Parse a string, separating SGR escape sequences from visible text.
    pub fn parse(line: &str) -> Self {
        let mut out = Decorated::default();
        let mut visible_runes = 0usize;
        let mut chars = line.chars().peekable();
        let mut pending = String::new();

        while let Some(c) = chars.next() {
            if c == '\x1b' && chars.peek() == Some(&'[') {
                // Consume CSI prefix.
                chars.next();
                pending.push('\x1b');
                pending.push('[');
                while let Some(&next) = chars.peek() {
                    chars.next();
                    pending.push(next);
                    // CSI parameters are `0x30..=0x3F`, intermediates
                    // are `0x20..=0x2F`, final byte is `0x40..=0x7E`.
                    if (0x40..=0x7E).contains(&(next as u32)) {
                        break;
                    }
                }
                if pending.ends_with('m') {
                    // Real SGR — record it.
                    out.decorations.push((visible_runes, std::mem::take(&mut pending)));
                } else {
                    // Other CSI: drop it (no visible effect we can replay
                    // safely; would clobber the layout if we kept it).
                    pending.clear();
                }
            } else if c == '\x1b' {
                // Lone ESC, plus whatever follows. Treat as a single
                // non-visible decoration of length 0; consume the next
                // char so we don't double-count.
                pending.push('\x1b');
                if let Some(next) = chars.next() {
                    pending.push(next);
                }
                out.decorations.push((visible_runes, std::mem::take(&mut pending)));
            } else {
                out.visible.push(c);
                visible_runes += 1;
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passthrough_when_no_escapes() {
        let d = Decorated::parse("plain text");
        assert_eq!(d.visible, "plain text");
        assert!(d.decorations.is_empty());
    }

    #[test]
    fn separates_color_codes() {
        let d = Decorated::parse("\x1b[31mred\x1b[0m and plain");
        assert_eq!(d.visible, "red and plain");
        assert_eq!(d.decorations.len(), 2);
        assert_eq!(d.decorations[0], (0, "\x1b[31m".to_string()));
        // After "red" — three visible runes.
        assert_eq!(d.decorations[1], (3, "\x1b[0m".to_string()));
    }

    #[test]
    fn drops_non_sgr_csi() {
        // ESC [ 2 J is "clear screen" — would corrupt our pane.
        let d = Decorated::parse("a\x1b[2Jb");
        assert_eq!(d.visible, "ab");
        assert!(d.decorations.is_empty());
    }

    #[test]
    fn empty_sgr_reset() {
        // `\x1b[m` is a SGR reset (parameters default to 0).
        let d = Decorated::parse("\x1b[mhello");
        assert_eq!(d.visible, "hello");
        assert_eq!(d.decorations, vec![(0, "\x1b[m".to_string())]);
    }

    #[test]
    fn consecutive_sgr_runs() {
        // Multiple SGR codes back-to-back at the same position.
        let d = Decorated::parse("\x1b[1m\x1b[31mX");
        assert_eq!(d.visible, "X");
        assert_eq!(d.decorations.len(), 2);
        assert_eq!(d.decorations[0], (0, "\x1b[1m".to_string()));
        assert_eq!(d.decorations[1], (0, "\x1b[31m".to_string()));
    }

    #[test]
    fn trailing_sgr_after_last_visible() {
        let d = Decorated::parse("hi\x1b[0m");
        assert_eq!(d.visible, "hi");
        // Recorded at index 2 (one past the last rune), so render
        // emits it AFTER the last char.
        assert_eq!(d.decorations, vec![(2, "\x1b[0m".to_string())]);
    }

    #[test]
    fn sgr_around_unicode_chars_keeps_rune_index() {
        let d = Decorated::parse("\x1b[31mé\x1b[0m");
        assert_eq!(d.visible, "é");
        assert_eq!(d.decorations.len(), 2);
        // The second SGR is recorded at rune-index 1 (after the
        // single visible rune), not at byte-index 3.
        assert_eq!(d.decorations[1].0, 1);
    }

    #[test]
    fn lone_escape_treated_as_zero_width_decoration() {
        // ESC followed by a non-`[` byte: stash both as one decoration.
        let d = Decorated::parse("a\x1b]b");
        assert_eq!(d.visible, "ab");
        assert_eq!(d.decorations, vec![(1, "\x1b]".to_string())]);
    }
}
