//! Field selection (`--delimiter` + `--nth`).
//!
//! Mirrors `src/tokenizer.go` from upstream fzf, simplified to the
//! pieces the matcher needs:
//!
//! - [`Range`] models a 1-based field index or span (`1`, `2..5`,
//!   `..3`, `4..`, `..`).  Negative indices count from the end.
//! - [`Delimiter`] picks how a line is split (awk-style whitespace
//!   default, fixed string, or regex).
//! - [`Token`] is one field plus its byte offset in the original line
//!   (`prefix_length`) so positions returned by the matcher can be
//!   mapped back to the original.
//! - [`tokenize`] splits, [`select_fields`] projects per `--nth`.

use regex::Regex;

/// `..` placeholder — meaning "open end" in either direction.
pub const RANGE_OPEN: i32 = 0;

/// A 1-based field index or span. `RANGE_OPEN` (= 0) on either side
/// means "open" — `Range { begin: 0, end: 0 }` matches every field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Range {
    pub begin: i32,
    pub end: i32,
}

impl Range {
    pub fn full() -> Self {
        Self { begin: RANGE_OPEN, end: RANGE_OPEN }
    }

    pub fn is_full(&self) -> bool {
        self.begin == RANGE_OPEN && self.end == RANGE_OPEN
    }

    fn new(begin: i32, end: i32) -> Self {
        // Mirror upstream's normalization: `1..N` collapses to open-start
        // when N != 1, and `..-1` collapses to open-end.
        let mut begin = begin;
        let mut end = end;
        if begin == 1 && end != 1 {
            begin = RANGE_OPEN;
        }
        if end == -1 {
            end = RANGE_OPEN;
        }
        Self { begin, end }
    }
}

/// Parse a range expression: `N`, `N..M`, `N..`, `..M`, `..`.
pub fn parse_range(s: &str) -> Option<Range> {
    if s == ".." {
        return Some(Range::new(RANGE_OPEN, RANGE_OPEN));
    }
    if let Some(rest) = s.strip_prefix("..") {
        let end: i32 = rest.parse().ok()?;
        if end == 0 {
            return None;
        }
        return Some(Range::new(RANGE_OPEN, end));
    }
    if let Some(rest) = s.strip_suffix("..") {
        let begin: i32 = rest.parse().ok()?;
        if begin == 0 {
            return None;
        }
        return Some(Range::new(begin, RANGE_OPEN));
    }
    if let Some((a, b)) = s.split_once("..") {
        let begin: i32 = a.parse().ok()?;
        let end: i32 = b.parse().ok()?;
        if begin == 0 || end == 0 || (begin < 0 && end > 0) {
            return None;
        }
        return Some(Range::new(begin, end));
    }
    let n: i32 = s.parse().ok()?;
    if n == 0 {
        return None;
    }
    Some(Range::new(n, n))
}

/// Parse a comma-separated list of ranges.
pub fn parse_ranges(s: &str) -> Result<Vec<Range>, String> {
    let mut out = Vec::new();
    for part in s.split(',').map(|p| p.trim()).filter(|p| !p.is_empty()) {
        let r = parse_range(part).ok_or_else(|| format!("invalid range {part:?}"))?;
        out.push(r);
    }
    Ok(out)
}

/// How a line is split into fields.
#[derive(Debug, Clone)]
pub enum Delimiter {
    /// fzf default — `\\S+\\s*` style: whitespace-separated, runs of
    /// non-space chars become tokens that include trailing whitespace.
    AwkWhitespace,
    /// Fixed string delimiter.
    Str(String),
    /// Regex delimiter.
    Regex(Regex),
}

impl Default for Delimiter {
    fn default() -> Self {
        Self::AwkWhitespace
    }
}

impl Delimiter {
    /// Build a delimiter from a CLI string. We treat the string as a
    /// regex when it has any of the metachars `^$.|?*+()[]\\{}` —
    /// matching fzf's heuristic. Plain text falls through as a fixed
    /// string for predictable splitting.
    pub fn from_user(s: &str) -> Result<Self, String> {
        if s.is_empty() {
            return Ok(Self::AwkWhitespace);
        }
        let metachar = s
            .chars()
            .any(|c| matches!(c, '^' | '$' | '.' | '|' | '?' | '*' | '+' | '(' | ')' | '[' | ']' | '\\' | '{' | '}'));
        if metachar {
            let re = Regex::new(s).map_err(|e| format!("invalid delimiter regex: {e}"))?;
            Ok(Self::Regex(re))
        } else {
            Ok(Self::Str(s.to_string()))
        }
    }
}

/// One field of a tokenized line.
///
/// `text` is the field's bytes (including any trailing delimiter, to
/// match upstream). `prefix_length` is the byte offset of `text`'s
/// start within the *original* line — used to translate matcher
/// positions back to the original.
#[derive(Debug, Clone)]
pub struct Token {
    pub text: String,
    pub prefix_length: usize,
}

/// Split `text` into tokens per `delimiter`. Always returns at least
/// one token for non-empty input (the whole line, when no delimiter
/// produces a split).
pub fn tokenize(text: &str, delimiter: &Delimiter) -> Vec<Token> {
    match delimiter {
        Delimiter::AwkWhitespace => awk_tokenize(text),
        Delimiter::Str(s) => str_tokenize(text, s),
        Delimiter::Regex(re) => regex_tokenize(text, re),
    }
}

/// Awk-style: leading whitespace becomes the prefix of token 0, then
/// each subsequent token is `\\S+\\s*` (a run of non-spaces followed
/// by trailing spaces, except the last token has no trailing).
fn awk_tokenize(text: &str) -> Vec<Token> {
    if text.is_empty() {
        return Vec::new();
    }
    let bytes = text.as_bytes();
    enum St {
        Nil,
        Black,
        White,
    }
    let mut state = St::Nil;
    let mut tokens: Vec<Token> = Vec::new();
    let mut prefix_length = 0usize;
    let mut begin = 0usize;
    let mut end = 0usize;
    for (idx, &b) in bytes.iter().enumerate() {
        let white = matches!(b, b'\t' | b' ' | b'\n');
        match state {
            St::Nil => {
                if white {
                    prefix_length += 1;
                } else {
                    state = St::Black;
                    begin = idx;
                    end = idx + 1;
                }
            }
            St::Black => {
                end = idx + 1;
                if white {
                    state = St::White;
                }
            }
            St::White => {
                if white {
                    end = idx + 1;
                } else {
                    tokens.push(Token {
                        text: bytes[begin..end].iter().map(|&b| b as char).collect(),
                        prefix_length,
                    });
                    prefix_length = end;
                    state = St::Black;
                    begin = idx;
                    end = idx + 1;
                }
            }
        }
    }
    if begin < end {
        tokens.push(Token {
            text: bytes[begin..end].iter().map(|&b| b as char).collect(),
            prefix_length,
        });
    }
    tokens
}

fn str_tokenize(text: &str, sep: &str) -> Vec<Token> {
    let mut out = Vec::new();
    let mut prefix_length = 0usize;
    let mut start = 0usize;
    while let Some(rel) = text[start..].find(sep) {
        let end = start + rel + sep.len();
        out.push(Token {
            text: text[start..end].to_string(),
            prefix_length,
        });
        prefix_length = end;
        start = end;
    }
    if start < text.len() {
        out.push(Token {
            text: text[start..].to_string(),
            prefix_length,
        });
    }
    out
}

fn regex_tokenize(text: &str, re: &Regex) -> Vec<Token> {
    let mut out = Vec::new();
    let mut last_end = 0usize;
    for m in re.find_iter(text) {
        let end = m.end();
        out.push(Token {
            text: text[last_end..end].to_string(),
            prefix_length: last_end,
        });
        last_end = end;
    }
    if last_end < text.len() {
        out.push(Token {
            text: text[last_end..].to_string(),
            prefix_length: last_end,
        });
    }
    out
}

/// Project `tokens` per the `--nth` ranges. Returns the selected
/// tokens, preserving their original prefix lengths so positions can
/// be remapped after matching.
///
/// Empty `nth` returns `tokens` unchanged.
pub fn select_fields(tokens: &[Token], nth: &[Range]) -> Vec<Token> {
    if nth.is_empty() {
        return tokens.to_vec();
    }
    let n = tokens.len() as i32;
    let mut out = Vec::new();
    for r in nth {
        if r.is_full() {
            out.extend(tokens.iter().cloned());
            continue;
        }
        let (begin, end) = (resolve(r.begin, n, true), resolve(r.end, n, false));
        if begin > end || begin < 0 {
            continue;
        }
        for i in begin..=end {
            if let Some(t) = tokens.get(i as usize) {
                out.push(t.clone());
            }
        }
    }
    out
}

/// Translate a 1-based, possibly-negative range bound into a 0-based
/// inclusive index into a `len`-element list. `is_begin` decides what
/// `RANGE_OPEN` means on this side.
fn resolve(raw: i32, len: i32, is_begin: bool) -> i32 {
    if raw == RANGE_OPEN {
        return if is_begin { 0 } else { len - 1 };
    }
    if raw < 0 {
        // -1 → last (len-1), -2 → second-to-last, …
        return len + raw;
    }
    raw - 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_range_variants() {
        assert_eq!(parse_range("3"), Some(Range::new(3, 3)));
        assert_eq!(parse_range(".."), Some(Range::full()));
        assert_eq!(parse_range("..5"), Some(Range::new(RANGE_OPEN, 5)));
        assert_eq!(parse_range("2.."), Some(Range::new(2, RANGE_OPEN)));
        assert_eq!(parse_range("2..4"), Some(Range::new(2, 4)));
        assert_eq!(parse_range("0"), None);
        assert_eq!(parse_range("abc"), None);
        assert_eq!(parse_range("-2..-1"), Some(Range::new(-2, RANGE_OPEN)));
    }

    #[test]
    fn parse_ranges_list() {
        let r = parse_ranges("1,3..5,..2").unwrap();
        assert_eq!(r.len(), 3);
    }

    #[test]
    fn awk_tokenize_basic() {
        let toks = awk_tokenize("  foo  bar baz  ");
        // Three tokens; prefix lengths reflect leading whitespace.
        assert_eq!(toks.len(), 3);
        assert_eq!(toks[0].text, "foo  ");
        assert_eq!(toks[0].prefix_length, 2); // 2 leading spaces
        assert_eq!(toks[1].text, "bar ");
        assert_eq!(toks[1].prefix_length, 7);
        assert_eq!(toks[2].text, "baz  ");
        assert_eq!(toks[2].prefix_length, 11);
    }

    #[test]
    fn str_tokenize_keeps_delimiter() {
        let toks = str_tokenize("a,b,c", ",");
        assert_eq!(toks.len(), 3);
        assert_eq!(toks[0].text, "a,");
        assert_eq!(toks[1].text, "b,");
        assert_eq!(toks[2].text, "c");
        assert_eq!(toks[0].prefix_length, 0);
        assert_eq!(toks[1].prefix_length, 2);
    }

    #[test]
    fn select_fields_single() {
        let toks = awk_tokenize("alpha beta gamma");
        let sel = select_fields(&toks, &[Range::new(2, 2)]);
        assert_eq!(sel.len(), 1);
        assert_eq!(sel[0].text, "beta ");
    }

    #[test]
    fn select_fields_open_end() {
        let toks = awk_tokenize("a b c d e");
        // 3.. → tokens 3, 4, 5
        let sel = select_fields(&toks, &[Range::new(3, RANGE_OPEN)]);
        assert_eq!(sel.iter().map(|t| t.text.as_str()).collect::<Vec<_>>(), vec!["c ", "d ", "e"]);
    }

    #[test]
    fn select_fields_negative() {
        let toks = awk_tokenize("a b c d e");
        let sel = select_fields(&toks, &[Range::new(-2, -1)]);
        assert_eq!(sel.iter().map(|t| t.text.as_str()).collect::<Vec<_>>(), vec!["d ", "e"]);
    }

    #[test]
    fn select_fields_out_of_bounds_returns_empty() {
        let toks = awk_tokenize("a b c"); // 3 tokens
        // Out-of-range positive index → empty.
        assert!(select_fields(&toks, &[Range::new(99, 99)]).is_empty());
        // Out-of-range negative index → empty.
        assert!(select_fields(&toks, &[Range::new(-99, -99)]).is_empty());
        // Mixed: in-range + out-of-range → only in-range emitted.
        let sel = select_fields(&toks, &[Range::new(2, 2), Range::new(99, 99)]);
        assert_eq!(sel.len(), 1);
        assert_eq!(sel[0].text, "b ");
    }

    #[test]
    fn select_fields_empty_input_yields_empty() {
        assert!(select_fields(&[], &[Range::new(1, 1)]).is_empty());
    }

    #[test]
    fn regex_tokenize_splits_on_pattern() {
        let re = regex::Regex::new(r"\s+").unwrap();
        let toks = regex_tokenize("foo   bar  baz", &re);
        // Each token includes the trailing whitespace match (matches awk-style).
        assert_eq!(toks.len(), 3);
        assert_eq!(toks[0].text, "foo   ");
        assert_eq!(toks[1].text, "bar  ");
        assert_eq!(toks[2].text, "baz");
        // Prefix lengths should be cumulative.
        assert_eq!(toks[0].prefix_length, 0);
        assert_eq!(toks[1].prefix_length, 6);
        assert_eq!(toks[2].prefix_length, 11);
    }

    #[test]
    fn parse_ranges_rejects_malformed_components() {
        assert!(parse_ranges("1,bogus,3").is_err());
        assert!(parse_ranges("0").is_err()); // 0 isn't a valid 1-based index
        assert!(parse_ranges("3..0").is_err()); // 0 invalid here too
    }

    #[test]
    fn delimiter_from_user_picks_string_or_regex() {
        let d = Delimiter::from_user(",").unwrap();
        assert!(matches!(d, Delimiter::Str(_)));
        let d = Delimiter::from_user(r"\s+").unwrap();
        assert!(matches!(d, Delimiter::Regex(_)));
    }
}
