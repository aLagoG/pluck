//! Scoring constants, character classes, and bonus tables.
//!
//! Values match `src/algo/algo.go` line-for-line so that scores
//! produced by `fuzzy_match_v2` against a given input/pattern equal
//! those produced by upstream fzf.

use crate::chars::Chars;

/// Base reward for a matched character.
pub const SCORE_MATCH: i16 = 16;
/// Penalty for opening a gap.
pub const SCORE_GAP_START: i16 = -3;
/// Penalty for extending an existing gap.
pub const SCORE_GAP_EXTENSION: i16 = -1;

/// Bonus for matches at a word boundary. Half of [`SCORE_MATCH`] so that
/// the bonus saturates after roughly 8 characters of gap.
pub const BONUS_BOUNDARY: i16 = SCORE_MATCH / 2;

/// Bonus contributed by non-word characters; needed for computing the
/// consecutive-chunk bonus when a chunk starts on a non-word char.
pub const BONUS_NON_WORD: i16 = SCORE_MATCH / 2;

/// camelCase / letter→number transition bonus. One step less than the
/// boundary bonus because such transitions don't usually carry a gap
/// before them (compare `FooBar` to `foo-bar`).
pub const BONUS_CAMEL_123: i16 = BONUS_BOUNDARY + SCORE_GAP_EXTENSION;

/// Minimum bonus given to characters inside a consecutive matching chunk.
pub const BONUS_CONSECUTIVE: i16 = -(SCORE_GAP_START + SCORE_GAP_EXTENSION);

/// Multiplier applied to the bonus for the *first* matched character.
pub const BONUS_FIRST_CHAR_MULTIPLIER: i16 = 2;

/// White/space characters fzf treats as word separators (mirrors the
/// upstream `whiteChars` constant — does not exactly equal Unicode
/// `White_Space`, e.g. it includes `\x85`, `\xA0`).
pub const WHITE_CHARS: &str = " \t\n\u{0B}\u{0C}\r\u{85}\u{A0}";

/// Classification of a single character.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum CharClass {
    White = 0,
    NonWord = 1,
    Delimiter = 2,
    Lower = 3,
    Upper = 4,
    Letter = 5,
    Number = 6,
}

impl CharClass {
    fn idx(self) -> usize {
        self as usize
    }
}

const NUM_CLASSES: usize = (CharClass::Number as usize) + 1;

/// Tunable scoring tables. Equivalent to the package-level globals in
/// upstream fzf, but bundled into a value so we can have multiple
/// schemes coexist (e.g. one matcher for paths, one for general use).
#[derive(Debug, Clone)]
pub struct Scoring {
    pub bonus_boundary_white: i16,
    pub bonus_boundary_delimiter: i16,
    pub initial_char_class: CharClass,
    delimiter_chars: &'static str,
    ascii_char_classes: [CharClass; 128],
    bonus_matrix: [[i16; NUM_CLASSES]; NUM_CLASSES],
}

/// Built-in scoring schemes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scheme {
    Default,
    Path,
    History,
}

impl Default for Scoring {
    fn default() -> Self {
        Self::init(Scheme::Default)
    }
}

impl Scoring {
    /// Build a scoring table for the given scheme. Equivalent to
    /// upstream's `algo.Init(scheme)`.
    pub fn init(scheme: Scheme) -> Self {
        let (bonus_boundary_white, bonus_boundary_delimiter, initial_char_class, delimiter_chars) =
            match scheme {
                Scheme::Default => (BONUS_BOUNDARY + 2, BONUS_BOUNDARY + 1, CharClass::White, "/,:;|"),
                Scheme::Path => {
                    // Upstream uses os.PathSeparator. We mirror Unix for now;
                    // Windows callers can construct a custom Scoring if needed.
                    (
                        BONUS_BOUNDARY,
                        BONUS_BOUNDARY + 1,
                        CharClass::Delimiter,
                        "/",
                    )
                }
                Scheme::History => (BONUS_BOUNDARY, BONUS_BOUNDARY, CharClass::White, "/,:;|"),
            };

        let mut ascii_char_classes = [CharClass::NonWord; 128];
        for (i, slot) in ascii_char_classes.iter_mut().enumerate() {
            let ch = i as u8 as char;
            *slot = if ch.is_ascii_lowercase() {
                CharClass::Lower
            } else if ch.is_ascii_uppercase() {
                CharClass::Upper
            } else if ch.is_ascii_digit() {
                CharClass::Number
            } else if WHITE_CHARS.contains(ch) {
                CharClass::White
            } else if delimiter_chars.contains(ch) {
                CharClass::Delimiter
            } else {
                CharClass::NonWord
            };
        }

        // Precompute bonus(prev, cur) for every class pair.
        let mut bonus_matrix = [[0i16; NUM_CLASSES]; NUM_CLASSES];
        let mut tmp = Self {
            bonus_boundary_white,
            bonus_boundary_delimiter,
            initial_char_class,
            delimiter_chars,
            ascii_char_classes,
            bonus_matrix,
        };
        for i in 0..NUM_CLASSES {
            for j in 0..NUM_CLASSES {
                bonus_matrix[i][j] = tmp.bonus_for(class_from_idx(i), class_from_idx(j));
            }
        }
        tmp.bonus_matrix = bonus_matrix;
        tmp
    }

    /// Classify a character. Hot path — the ASCII branch is a single
    /// table lookup.
    pub fn char_class_of(&self, ch: char) -> CharClass {
        let code = ch as u32;
        if code < 128 {
            self.ascii_char_classes[code as usize]
        } else {
            self.char_class_of_non_ascii(ch)
        }
    }

    fn char_class_of_non_ascii(&self, ch: char) -> CharClass {
        if ch.is_lowercase() {
            CharClass::Lower
        } else if ch.is_uppercase() {
            CharClass::Upper
        } else if ch.is_numeric() {
            CharClass::Number
        } else if ch.is_alphabetic() {
            CharClass::Letter
        } else if ch.is_whitespace() {
            CharClass::White
        } else if self.delimiter_chars.contains(ch) {
            CharClass::Delimiter
        } else {
            CharClass::NonWord
        }
    }

    /// Bonus for a transition from `prev_class` to `class`. Used both
    /// at table-init time and as a fallback; the matcher reads from
    /// [`bonus_at`] which goes through the precomputed matrix.
    pub fn bonus_for(&self, prev_class: CharClass, class: CharClass) -> i16 {
        if class > CharClass::NonWord {
            match prev_class {
                CharClass::White => return self.bonus_boundary_white,
                CharClass::Delimiter => return self.bonus_boundary_delimiter,
                CharClass::NonWord => return BONUS_BOUNDARY,
                _ => {}
            }
        }

        // camelCase / letter-to-number transitions.
        if (prev_class == CharClass::Lower && class == CharClass::Upper)
            || (prev_class != CharClass::Number && class == CharClass::Number)
        {
            return BONUS_CAMEL_123;
        }

        match class {
            CharClass::NonWord | CharClass::Delimiter => BONUS_NON_WORD,
            CharClass::White => self.bonus_boundary_white,
            _ => 0,
        }
    }

    pub fn bonus_matrix(&self, prev: CharClass, cur: CharClass) -> i16 {
        self.bonus_matrix[prev.idx()][cur.idx()]
    }

    /// Bonus for the position `idx` within `input`. `idx == 0` returns
    /// the boundary-after-whitespace bonus.
    pub fn bonus_at(&self, input: &Chars, idx: usize) -> i16 {
        if idx == 0 {
            return self.bonus_boundary_white;
        }
        self.bonus_matrix(
            self.char_class_of(input.get(idx - 1)),
            self.char_class_of(input.get(idx)),
        )
    }
}

fn class_from_idx(i: usize) -> CharClass {
    match i {
        0 => CharClass::White,
        1 => CharClass::NonWord,
        2 => CharClass::Delimiter,
        3 => CharClass::Lower,
        4 => CharClass::Upper,
        5 => CharClass::Letter,
        _ => CharClass::Number,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_scheme_classes() {
        let s = Scoring::init(Scheme::Default);
        assert_eq!(s.char_class_of('a'), CharClass::Lower);
        assert_eq!(s.char_class_of('Z'), CharClass::Upper);
        assert_eq!(s.char_class_of('5'), CharClass::Number);
        assert_eq!(s.char_class_of('/'), CharClass::Delimiter);
        assert_eq!(s.char_class_of(' '), CharClass::White);
        assert_eq!(s.char_class_of('!'), CharClass::NonWord);
    }

    #[test]
    fn path_scheme_uses_slash_only() {
        let s = Scoring::init(Scheme::Path);
        assert_eq!(s.char_class_of('/'), CharClass::Delimiter);
        assert_eq!(s.char_class_of(','), CharClass::NonWord);
    }
}
