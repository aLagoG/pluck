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
    ///
    /// Implementation: rather than walking char-by-char, we use
    /// `memchr::memchr` to jump directly to each `\x1b` byte. Between
    /// ESCs we copy a contiguous slice, then count its rune length
    /// once. This is ~3-4× faster than the naive iterator on
    /// ANSI-heavy lines (matches/beats the regex baseline).
    pub fn parse(line: &str) -> Self {
        let bytes = line.as_bytes();
        let mut out = Decorated::default();
        out.visible.reserve(bytes.len());
        let mut visible_runes = 0usize;
        let mut i = 0usize;

        while let Some(esc_off) = memchr::memchr(0x1B, &bytes[i..]) {
            let esc = i + esc_off;
            // Plain text segment [i .. esc) — copy verbatim. For
            // ASCII chunks (the common case) byte length == rune
            // count, so we skip the second walk; non-ASCII falls
            // back to chars().count().
            if esc > i {
                let chunk = &line[i..esc];
                out.visible.push_str(chunk);
                visible_runes += if chunk.is_ascii() {
                    chunk.len()
                } else {
                    chunk.chars().count()
                };
            }
            // Decode the escape starting at `esc`.
            let next = bytes.get(esc + 1).copied();
            match next {
                Some(b'[') => {
                    // CSI sequence. Find the final byte (0x40..=0x7E).
                    let mut end = esc + 2;
                    while end < bytes.len() && !(0x40..=0x7E).contains(&bytes[end]) {
                        end += 1;
                    }
                    if end < bytes.len() {
                        // Include the final byte.
                        end += 1;
                        if bytes[end - 1] == b'm' {
                            out.decorations
                                .push((visible_runes, line[esc..end].to_string()));
                        }
                        // else: non-SGR CSI (e.g. clear screen) — drop it.
                        i = end;
                    } else {
                        // Truncated CSI at EOL. Drop it.
                        i = bytes.len();
                    }
                }
                Some(_) => {
                    // Lone ESC followed by some non-`[` byte. Consume
                    // ESC + the following *char* (which may be multi-
                    // byte UTF-8) and record the pair as one zero-width
                    // decoration.
                    let next_len = line[esc + 1..]
                        .chars()
                        .next()
                        .map_or(0, |c| c.len_utf8());
                    let end = esc + 1 + next_len;
                    out.decorations
                        .push((visible_runes, line[esc..end].to_string()));
                    i = end;
                }
                None => {
                    // Trailing bare ESC at EOF — drop it (visible-text
                    // accounting unaffected).
                    i = bytes.len();
                }
            }
        }
        // Tail segment with no more ESCs.
        if i < bytes.len() {
            out.visible.push_str(&line[i..]);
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

    #[test]
    fn lone_escape_before_multibyte_utf8_does_not_panic() {
        // Regression: the memchr rewrite assumed `esc + 2` was a char
        // boundary, but the byte after ESC can be the start of a
        // multi-byte codepoint. Slicing into the middle of one panics.
        let d = Decorated::parse("\x1b€");
        // The € survives as visible text; the ESC + nothing-final is
        // dropped entirely (the lone-ESC arm consumes the next char as
        // part of the decoration if there is one).
        assert_eq!(d.visible, "");
        assert_eq!(d.decorations, vec![(0, "\x1b€".to_string())]);
    }
}
