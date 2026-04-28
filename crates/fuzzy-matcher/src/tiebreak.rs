//! Result-ordering criteria.
//!
//! Mirrors fzf's `--tiebreak`. A complete sort key is a sequence of
//! `Tiebreak`s; score always sorts first, then ties are broken by the
//! configured criteria in order, with the original input index as the
//! final implicit tiebreak.
//!
//! Each criterion produces a `u16`, smaller-is-better, so we can compose
//! them into a single tuple comparison.

use crate::pattern::PatternMatch;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tiebreak {
    /// Number of characters between the first whitespace before the
    /// match and the first after it (smaller = tighter chunk).
    Chunk,
    /// Trim length of the input line.
    Length,
    /// Distance from the last `/` or `\\` before the match.
    Pathname,
    /// Start position of the match within the (left-trimmed) input.
    Begin,
    /// Inverse of the end position, so later-ending matches sort
    /// behind earlier-ending ones at equal score (matches upstream).
    End,
}

/// Default tiebreak chains for each scoring scheme.
pub fn default_tiebreaks_for_scheme(scheme: crate::score::Scheme) -> Vec<Tiebreak> {
    use crate::score::Scheme::*;
    match scheme {
        Default => vec![Tiebreak::Length],
        Path => vec![Tiebreak::Pathname, Tiebreak::Length],
        History => vec![],
    }
}

/// Compose a sort key for one match. Smaller is better at every slot.
///
/// The slot layout is `[score_inverse, tb1, tb2, ...]` so a single
/// `Vec` comparison yields the right ordering. We use `u16::MAX -
/// score` for the score slot (matches upstream's "MaxUint16 - score"
/// inversion).
pub fn sort_key(score: i32, m: &PatternMatch, line: &str, tiebreaks: &[Tiebreak]) -> Vec<u16> {
    let mut key = Vec::with_capacity(1 + tiebreaks.len());
    let score_clamped = score.clamp(0, u16::MAX as i32) as u16;
    key.push(u16::MAX - score_clamped);

    // Bounds derived from the match offsets; in extended mode we have
    // multiple offsets, so collapse to (min_begin, min_end, max_end).
    let (min_begin, min_end, max_end, valid) = bounds(&m.offsets);

    for &tb in tiebreaks {
        let v = match tb {
            Tiebreak::Length => trim_length(line) as u16,
            Tiebreak::Chunk => {
                if valid {
                    chunk_length(line, min_begin, max_end) as u16
                } else {
                    u16::MAX
                }
            }
            Tiebreak::Pathname => {
                if valid {
                    pathname_distance(line, min_begin)
                } else {
                    u16::MAX
                }
            }
            Tiebreak::Begin => {
                if valid {
                    let prefix = leading_white(line, min_begin);
                    saturating_diff(min_end, prefix) as u16
                } else {
                    u16::MAX
                }
            }
            Tiebreak::End => {
                if valid {
                    let prefix = leading_white(line, min_begin);
                    let trim = trim_length(line) as i32 + 1;
                    let weighted = (u16::MAX as i32) * (max_end - prefix) / trim;
                    (u16::MAX as i32 - weighted).clamp(0, u16::MAX as i32) as u16
                } else {
                    u16::MAX
                }
            }
        };
        key.push(v);
    }
    key
}

fn bounds(offsets: &[(i32, i32)]) -> (i32, i32, i32, bool) {
    let mut min_begin = i32::MAX;
    let mut min_end = i32::MAX;
    let mut max_end = 0;
    let mut valid = false;
    for &(b, e) in offsets {
        if b < e {
            min_begin = min_begin.min(b);
            min_end = min_end.min(e);
            max_end = max_end.max(e);
            valid = true;
        }
    }
    (min_begin, min_end, max_end, valid)
}

fn trim_length(line: &str) -> usize {
    let trimmed = line.trim();
    trimmed.chars().count()
}

fn chunk_length(line: &str, min_begin: i32, max_end: i32) -> usize {
    let chars: Vec<char> = line.chars().collect();
    let n = chars.len() as i32;
    let mut b = min_begin.max(0);
    let mut e = max_end.min(n);
    while b >= 1 {
        if chars[(b - 1) as usize].is_whitespace() {
            break;
        }
        b -= 1;
    }
    while e < n {
        if chars[e as usize].is_whitespace() {
            break;
        }
        e += 1;
    }
    (e - b).max(0) as usize
}

fn pathname_distance(line: &str, min_begin: i32) -> u16 {
    let bytes = line.as_bytes();
    let mut last_delim: i32 = -1;
    for i in (0..bytes.len()).rev() {
        if bytes[i] == b'/' || bytes[i] == b'\\' {
            last_delim = i as i32;
            break;
        }
    }
    if last_delim <= min_begin {
        saturating_diff(min_begin, last_delim) as u16
    } else {
        u16::MAX
    }
}

fn leading_white(line: &str, min_begin: i32) -> i32 {
    let mut i: i32 = 0;
    for (idx, c) in line.chars().enumerate() {
        i = idx as i32;
        if i == min_begin || !c.is_whitespace() {
            break;
        }
    }
    i
}

fn saturating_diff(a: i32, b: i32) -> i32 {
    (a - b).max(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pattern::PatternMatch;

    fn pm(score: i32, offs: &[(i32, i32)]) -> PatternMatch {
        PatternMatch {
            score,
            offsets: offs.to_vec(),
            positions: None,
        }
    }

    #[test]
    fn score_only_orders_descending() {
        let a = sort_key(50, &pm(50, &[(0, 1)]), "a", &[]);
        let b = sort_key(60, &pm(60, &[(0, 1)]), "b", &[]);
        assert!(b < a, "higher score should sort first");
    }

    #[test]
    fn length_breaks_score_ties() {
        let a = sort_key(50, &pm(50, &[(0, 3)]), "abc", &[Tiebreak::Length]);
        let b = sort_key(50, &pm(50, &[(0, 3)]), "abcdef", &[Tiebreak::Length]);
        assert!(a < b, "shorter line wins on length tiebreak");
    }

    #[test]
    fn pathname_prefers_short_distance() {
        // "foo/bar.txt", match at "bar" → 4 chars from '/'
        // "wow/very/long/bar.txt", match at "bar" → 4 chars from '/'
        // Lengths differ — same pathname, length tiebreaks
        let p = "foo/bar.txt";
        let q = "wow/very/long/bar.txt";
        let a = sort_key(50, &pm(50, &[(4, 7)]), p, &[Tiebreak::Pathname]);
        let b = sort_key(50, &pm(50, &[(14, 17)]), q, &[Tiebreak::Pathname]);
        // Both have distance 4 from the last delimiter.
        assert_eq!(a, b);
    }

    #[test]
    fn begin_prefers_earlier_match() {
        let line = "  hello world";
        // "hello" (start=2,end=7) should sort before "world" (start=8,end=13)
        let a = sort_key(0, &pm(0, &[(2, 7)]), line, &[Tiebreak::Begin]);
        let b = sort_key(0, &pm(0, &[(8, 13)]), line, &[Tiebreak::Begin]);
        assert!(a < b);
    }
}
