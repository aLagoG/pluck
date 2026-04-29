//! Match functions ported from `src/algo/algo.go`.
//!
//! Each match function follows the same shape so they're interchangeable
//! through the [`MatchFn`] alias. Callers supply a [`Scoring`] table
//! (built once at startup), an input [`Chars`], a pattern (`&[char]`),
//! and an optional reusable [`Slab`].
//!
//! Conventions copied from upstream:
//! - `pattern` must already be lowercased when `case_sensitive == false`.
//! - `pattern` must already be normalized when `normalize == true`.
//! - `forward = false` searches right-to-left (used for backward fuzzy).

use crate::chars::Chars;
use crate::normalize::normalize_rune;
use crate::score::{
    CharClass, Scoring, BONUS_BOUNDARY, BONUS_CONSECUTIVE, BONUS_FIRST_CHAR_MULTIPLIER,
    SCORE_GAP_EXTENSION, SCORE_GAP_START, SCORE_MATCH,
};
use crate::slab::Slab;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MatchResult {
    pub start: i32,
    pub end: i32,
    pub score: i32,
}

impl MatchResult {
    pub const NONE: MatchResult = MatchResult { start: -1, end: -1, score: 0 };
}

/// Common signature for all match functions. Borrowed mutably from the
/// slab so callers can reuse buffers; everything else is by reference.
pub type MatchFn = fn(
    scoring: &Scoring,
    case_sensitive: bool,
    normalize: bool,
    forward: bool,
    input: &Chars,
    pattern: &[char],
    with_pos: bool,
    slab: Option<&mut Slab>,
) -> (MatchResult, Option<Vec<usize>>);

// ---------------------------------------------------------------------------
// Internal helpers
// ---------------------------------------------------------------------------

/// `index` if `forward`, else mirrored about `max - 1`.
#[inline]
fn index_at(index: usize, max: usize, forward: bool) -> usize {
    if forward {
        index
    } else {
        max - index - 1
    }
}

#[inline]
fn pos_array(with_pos: bool, len: usize) -> Option<Vec<usize>> {
    if with_pos {
        Some(Vec::with_capacity(len))
    } else {
        None
    }
}

/// Lowercase a rune cheaply.
///
/// Mirrors the upstream inline lowercase trick: the ASCII branch is a
/// single comparison + add, and only non-ASCII characters fall through
/// to the unicode tables.
#[inline]
fn to_lower(ch: char) -> char {
    if ch.is_ascii_uppercase() {
        ((ch as u8) + 32) as char
    } else if (ch as u32) > 127 {
        ch.to_lowercase().next().unwrap_or(ch)
    } else {
        ch
    }
}

/// Equivalent of upstream's `IndexByteTwo`: find the first occurrence
/// of either `b1` or `b2` in `haystack`.
///
/// Upstream fzf hand-rolled AMD64 + ARM64 assembly for this hot path.
/// The `memchr` crate's `memchr2` is SIMD-accelerated on both
/// architectures (SSE2 baseline + AVX2 runtime detection on x86_64,
/// NEON on aarch64) and benchmarks within ~5 % of fzf's ASM in
/// micro-benches. Sticking with `memchr` keeps us portable and
/// auto-tuned per platform.
#[inline]
fn index_byte_two(haystack: &[u8], b1: u8, b2: u8) -> Option<usize> {
    memchr::memchr2(b1, b2, haystack)
}

/// Equivalent of upstream's `lastIndexByteTwo`.
#[inline]
fn last_index_byte_two(haystack: &[u8], b1: u8, b2: u8) -> Option<usize> {
    memchr::memrchr2(b1, b2, haystack)
}

/// Try to skip ahead in the byte slice to the next position of `b`,
/// case-folded for ASCII letters when `case_sensitive == false`.
fn try_skip(input: &Chars, case_sensitive: bool, b: u8, from: usize) -> Option<usize> {
    let bytes = input.bytes()?;
    let slice = &bytes[from..];
    let idx = if !case_sensitive && b.is_ascii_lowercase() {
        index_byte_two(slice, b, b - 32)
    } else {
        memchr::memchr(b, slice)
    }?;
    Some(from + idx)
}

fn is_ascii(runes: &[char]) -> bool {
    runes.iter().all(|&r| (r as u32) < 128)
}

/// True when `ascii_fuzzy_index` would do real work. When `false`,
/// the function would return `(Some(0), input.len())` immediately,
/// so callers can skip the dispatch entirely.
#[inline]
fn fast_path_applicable(input: &Chars) -> bool {
    input.is_bytes()
}

/// Quick ASCII-only feasibility check + bounds tightening.
///
/// Returns `(min_idx, max_idx)` such that any successful match must
/// lie within `input[min_idx..max_idx]`. `(None, _)` means there's no
/// chance of a match. `(Some(0), len)` means we couldn't tighten
/// anything (e.g. the input contains non-ASCII).
///
/// Callers should consult [`Chars::is_bytes`] before invoking this —
/// when the input is rune-stored the function is a guaranteed no-op
/// that returns `(Some(0), input.len())`. The tiny perf win for
/// non-ASCII inputs is the point of [`fast_path_applicable`].
fn ascii_fuzzy_index(
    input: &Chars,
    pattern: &[char],
    case_sensitive: bool,
) -> (Option<usize>, usize) {
    let Some(bytes) = input.bytes() else {
        return (Some(0), input.len());
    };
    if !is_ascii(pattern) {
        return (None, 0);
    }
    let mut first_idx = 0usize;
    let mut idx = 0usize;
    let mut last_idx = 0usize;
    let mut last_byte: u8 = 0;
    for (pidx, &pchar) in pattern.iter().enumerate() {
        let b = pchar as u8;
        last_byte = b;
        let Some(found) = try_skip(input, case_sensitive, b, idx) else {
            return (None, 0);
        };
        idx = found;
        if pidx == 0 && idx > 0 {
            first_idx = idx - 1;
        }
        last_idx = idx;
        idx += 1;
    }
    // Trim the right side using the last appearance of the final pattern char.
    let scope_start = last_idx + 1;
    if scope_start < bytes.len() {
        let tail = &bytes[scope_start..];
        let end = if !case_sensitive && last_byte.is_ascii_lowercase() {
            last_index_byte_two(tail, last_byte, last_byte - 32)
        } else {
            memchr::memrchr(last_byte, tail)
        };
        if let Some(end) = end {
            return (Some(first_idx), last_idx + 1 + end + 1);
        }
    }
    (Some(first_idx), last_idx + 1)
}

/// Fold a character per the matcher's options (lowercase, then maybe
/// normalize). Used by every match function for input characters.
#[inline]
fn fold(mut ch: char, case_sensitive: bool, normalize: bool) -> char {
    if !case_sensitive {
        ch = to_lower(ch);
    }
    if normalize {
        ch = normalize_rune(ch);
    }
    ch
}

/// Core scoring loop, equivalent to upstream `calculateScore`. Used by
/// V1 and the exact/prefix/suffix matchers.
fn calculate_score(
    scoring: &Scoring,
    case_sensitive: bool,
    normalize: bool,
    text: &Chars,
    pattern: &[char],
    sidx: usize,
    eidx: usize,
    with_pos: bool,
) -> (i32, Option<Vec<usize>>) {
    let mut pidx = 0usize;
    let mut score = 0i32;
    let mut in_gap = false;
    let mut consecutive = 0i32;
    let mut first_bonus: i16 = 0;
    let mut pos = pos_array(with_pos, pattern.len());

    let mut prev_class = scoring.initial_char_class;
    if sidx > 0 {
        prev_class = scoring.char_class_of(text.get(sidx - 1));
    }
    for idx in sidx..eidx {
        let raw = text.get(idx);
        let class = scoring.char_class_of(raw);
        let ch = fold(raw, case_sensitive, normalize);
        if pidx < pattern.len() && ch == pattern[pidx] {
            if let Some(p) = pos.as_mut() {
                p.push(idx);
            }
            score += SCORE_MATCH as i32;
            let mut bonus = scoring.bonus_matrix(prev_class, class);
            if consecutive == 0 {
                first_bonus = bonus;
            } else {
                if bonus >= BONUS_BOUNDARY && bonus > first_bonus {
                    first_bonus = bonus;
                }
                bonus = bonus.max(first_bonus).max(BONUS_CONSECUTIVE);
            }
            if pidx == 0 {
                score += (bonus * BONUS_FIRST_CHAR_MULTIPLIER) as i32;
            } else {
                score += bonus as i32;
            }
            in_gap = false;
            consecutive += 1;
            pidx += 1;
        } else {
            if in_gap {
                score += SCORE_GAP_EXTENSION as i32;
            } else {
                score += SCORE_GAP_START as i32;
            }
            in_gap = true;
            consecutive = 0;
            first_bonus = 0;
        }
        prev_class = class;
    }
    (score, pos)
}

// Slab reuse is a follow-up: today every match call allocates fresh
// `Vec`s for its scratch space. The Slab parameter still rides through
// the API so the signatures stay stable.

// ---------------------------------------------------------------------------
// FuzzyMatchV2 — the optimal Smith-Waterman variant
// ---------------------------------------------------------------------------

const MAX_PATTERN_LEN: usize = 1000;

pub fn fuzzy_match_v2(
    scoring: &Scoring,
    case_sensitive: bool,
    normalize: bool,
    forward: bool,
    input: &Chars,
    pattern: &[char],
    with_pos: bool,
    slab: Option<&mut Slab>,
) -> (MatchResult, Option<Vec<usize>>) {
    let m = pattern.len();
    if m == 0 {
        return (MatchResult { start: 0, end: 0, score: 0 }, pos_array(with_pos, m));
    }
    let n_full = input.len();
    if m > n_full {
        return (MatchResult::NONE, None);
    }

    // Long-pattern fallback: V2 needs N*M of i16 working memory.
    if m > MAX_PATTERN_LEN {
        return fuzzy_match_v1(
            scoring,
            case_sensitive,
            normalize,
            forward,
            input,
            pattern,
            with_pos,
            slab,
        );
    }

    // Phase 1: ASCII fuzzy index — narrows the search window.
    let (min_opt, max_idx) = ascii_fuzzy_index(input, pattern, case_sensitive);
    let Some(min_idx) = min_opt else {
        return (MatchResult::NONE, None);
    };
    let n = max_idx - min_idx;

    // Pre-allocate every buffer V2 might touch — including Phase 3's
    // h/c, sized to the worst-case n*m. Doing this here means we can
    // hand out independent &mut field borrows without juggling the
    // slab borrow itself across phases.
    let mut owned_h0;
    let mut owned_c0;
    let mut owned_b;
    let mut owned_f;
    let mut owned_t;
    let mut owned_h;
    let mut owned_c;
    let (h0, c0, b, f, t, h_full, c_full): (
        &mut [i16],
        &mut [i16],
        &mut [i16],
        &mut [i32],
        &mut [u32],
        &mut [i16],
        &mut [i16],
    ) = match slab {
        Some(slab) => {
            slab.ensure_v2(n, m, n * m);
            (
                &mut slab.h0[..n],
                &mut slab.c0[..n],
                &mut slab.b[..n],
                &mut slab.f[..m],
                &mut slab.t[..n],
                &mut slab.h[..n * m],
                &mut slab.c[..n * m],
            )
        }
        None => {
            owned_h0 = vec![0i16; n];
            owned_c0 = vec![0i16; n];
            owned_b = vec![0i16; n];
            owned_f = vec![0i32; m];
            owned_t = vec![0u32; n];
            owned_h = vec![0i16; n * m];
            owned_c = vec![0i16; n * m];
            (
                &mut owned_h0[..],
                &mut owned_c0[..],
                &mut owned_b[..],
                &mut owned_f[..],
                &mut owned_t[..],
                &mut owned_h[..],
                &mut owned_c[..],
            )
        }
    };

    // Copy the windowed input into `t` as raw codepoints. Pull
    // directly from the `Chars` storage to avoid an intermediate
    // `Vec<char>` allocation that would defeat the slab reuse.
    for (off, slot) in t.iter_mut().enumerate() {
        *slot = input.get(min_idx + off) as u32;
    }

    // Phase 2: per-position bonus + first occurrences of each pattern char.
    let mut max_score: i16 = 0;
    let mut max_score_pos: usize = 0;
    let mut pidx = 0usize;
    let mut last_idx = 0usize;
    let pchar0 = pattern[0];
    let mut pchar = pchar0;
    let mut prev_h0: i16 = 0;
    let mut prev_class = scoring.initial_char_class;
    let mut in_gap = false;

    for off in 0..n {
        let raw_u32 = t[off];
        let raw = char::from_u32(raw_u32).unwrap_or('\u{FFFD}');
        let class = scoring.char_class_of(raw);
        let ch = {
            let mut c = raw;
            if !case_sensitive && class == CharClass::Upper {
                c = to_lower(c);
            }
            if normalize && raw_u32 > 127 {
                c = normalize_rune(c);
            }
            t[off] = c as u32;
            c
        };
        let bonus = scoring.bonus_matrix(prev_class, class);
        b[off] = bonus;
        prev_class = class;

        if ch == pchar {
            if pidx < m {
                f[pidx] = off as i32;
                pidx += 1;
                pchar = pattern[pidx.min(m - 1)];
            }
            last_idx = off;
        }

        if ch == pchar0 {
            let score = SCORE_MATCH + bonus * BONUS_FIRST_CHAR_MULTIPLIER;
            h0[off] = score;
            c0[off] = 1;
            if m == 1
                && ((forward && score > max_score) || (!forward && score >= max_score))
            {
                max_score = score;
                max_score_pos = off;
                if forward && bonus >= BONUS_BOUNDARY {
                    break;
                }
            }
            in_gap = false;
        } else {
            h0[off] = if in_gap {
                (prev_h0 + SCORE_GAP_EXTENSION).max(0)
            } else {
                (prev_h0 + SCORE_GAP_START).max(0)
            };
            c0[off] = 0;
            in_gap = true;
        }
        prev_h0 = h0[off];
    }

    if pidx != m {
        return (MatchResult::NONE, None);
    }
    if m == 1 {
        let result = MatchResult {
            start: (min_idx + max_score_pos) as i32,
            end: (min_idx + max_score_pos + 1) as i32,
            score: max_score as i32,
        };
        if !with_pos {
            return (result, None);
        }
        return (result, Some(vec![min_idx + max_score_pos]));
    }

    // Phase 3: build the H/C matrices for rows 1..M.
    let f0 = f[0] as usize;
    let width = last_idx - f0 + 1;
    // Slice from the pre-allocated worst-case storage. The buffers
    // were freshly zeroed by `ensure_v2`, so we don't need to clear
    // them again.
    let h = &mut h_full[..width * m];
    let c = &mut c_full[..width * m];
    h[..width].copy_from_slice(&h0[f0..=last_idx]);
    c[..width].copy_from_slice(&c0[f0..=last_idx]);

    for off in 0..(m - 1) {
        let pidx = off + 1;
        let f_row = f[pidx] as usize;
        let pchar = pattern[pidx];
        let row = pidx * width;
        let mut in_gap = false;

        // We zero `Hleft[0]` per upstream invariant.
        // Hleft[off] corresponds to H[row + (f_row - f0) - 1 + off].
        let base = row + f_row - f0;
        if base > 0 {
            h[base - 1] = 0;
        }

        for col_off in 0..(last_idx + 1 - f_row) {
            let col = f_row + col_off;
            let ch = char::from_u32(t[col]).unwrap_or('\u{FFFD}');
            let mut s1: i16 = 0;
            let mut consecutive_count: i16 = 0;
            let s2 = if in_gap {
                h[base - 1 + col_off] + SCORE_GAP_EXTENSION
            } else {
                h[base - 1 + col_off] + SCORE_GAP_START
            };

            if pchar == ch {
                let h_diag = h[base - 1 - width + col_off];
                s1 = h_diag + SCORE_MATCH;
                let mut bonus = b[col];
                consecutive_count = c[base - 1 - width + col_off] + 1;
                if consecutive_count > 1 {
                    // `col + 1 - count` rather than `col - count + 1` so the
                    // subtraction can't underflow `usize` even when col == count - 1.
                    let fb = b[col + 1 - consecutive_count as usize];
                    if bonus >= BONUS_BOUNDARY && bonus > fb {
                        consecutive_count = 1;
                    } else {
                        bonus = bonus.max(BONUS_CONSECUTIVE).max(fb);
                    }
                }
                if s1 + bonus < s2 {
                    s1 += b[col];
                    consecutive_count = 0;
                } else {
                    s1 += bonus;
                }
            }
            c[base + col_off] = consecutive_count;

            in_gap = s1 < s2;
            let score = s1.max(s2).max(0);
            if pidx == m - 1
                && ((forward && score > max_score) || (!forward && score >= max_score))
            {
                max_score = score;
                max_score_pos = col;
            }
            h[base + col_off] = score;
        }
    }

    // Phase 4: optional backtrace.
    let mut pos = pos_array(with_pos, m);
    let mut j = f0;
    if with_pos {
        let mut i = m - 1;
        j = max_score_pos;
        let mut prefer_match = true;
        loop {
            let row = i * width;
            let j0 = j - f0;
            let s = h[row + j0];
            let mut s1 = 0i16;
            let mut s2 = 0i16;
            if i > 0 && j >= f[i] as usize {
                s1 = h[row - width + j0 - 1];
            }
            if j > f[i] as usize {
                s2 = h[row + j0 - 1];
            }
            if s > s1 && (s > s2 || (s == s2 && prefer_match)) {
                pos.as_mut().unwrap().push(j + min_idx);
                if i == 0 {
                    break;
                }
                i -= 1;
            }
            prefer_match = c[row + j0] > 1
                || (row + width + j0 + 1 < c.len() && c[row + width + j0 + 1] > 0);
            if j == 0 {
                break;
            }
            j -= 1;
        }
    }
    (
        MatchResult {
            start: (min_idx + j) as i32,
            end: (min_idx + max_score_pos + 1) as i32,
            score: max_score as i32,
        },
        pos,
    )
}

// ---------------------------------------------------------------------------
// FuzzyMatchV1 — fast greedy fuzzy match (forward then backward shrink)
// ---------------------------------------------------------------------------

pub fn fuzzy_match_v1(
    scoring: &Scoring,
    case_sensitive: bool,
    normalize: bool,
    forward: bool,
    text: &Chars,
    pattern: &[char],
    with_pos: bool,
    _slab: Option<&mut Slab>,
) -> (MatchResult, Option<Vec<usize>>) {
    if pattern.is_empty() {
        return (MatchResult { start: 0, end: 0, score: 0 }, None);
    }
    // Skip the ASCII fast-path entirely when input is rune-stored —
    // the function would return `(Some(0), len)` immediately.
    if fast_path_applicable(text) {
        let (min_opt, _) = ascii_fuzzy_index(text, pattern, case_sensitive);
        if min_opt.is_none() {
            return (MatchResult::NONE, None);
        }
    }

    let mut pidx = 0usize;
    let mut sidx: Option<usize> = None;
    let mut eidx: Option<usize> = None;
    let len_runes = text.len();
    let len_pattern = pattern.len();

    for index in 0..len_runes {
        let raw = text.get(index_at(index, len_runes, forward));
        let ch = fold(raw, case_sensitive, normalize);
        let pchar = pattern[index_at(pidx, len_pattern, forward)];
        if ch == pchar {
            if sidx.is_none() {
                sidx = Some(index);
            }
            pidx += 1;
            if pidx == len_pattern {
                eidx = Some(index + 1);
                break;
            }
        }
    }

    let (Some(mut start), Some(mut end)) = (sidx, eidx) else {
        return (MatchResult::NONE, None);
    };

    pidx -= 1;
    let mut index = end - 1;
    loop {
        let tidx = index_at(index, len_runes, forward);
        let raw = text.get(tidx);
        let ch = fold(raw, case_sensitive, normalize);
        let p_inner = index_at(pidx, len_pattern, forward);
        let pchar = pattern[p_inner];
        if ch == pchar {
            if pidx == 0 {
                start = index;
                break;
            }
            pidx -= 1;
        }
        if index == 0 {
            break;
        }
        index -= 1;
        if index < start {
            break;
        }
    }

    if !forward {
        let new_start = len_runes - end;
        let new_end = len_runes - start;
        start = new_start;
        end = new_end;
    }

    let (score, pos) = calculate_score(
        scoring,
        case_sensitive,
        normalize,
        text,
        pattern,
        start,
        end,
        with_pos,
    );
    (
        MatchResult {
            start: start as i32,
            end: end as i32,
            score,
        },
        pos,
    )
}

// ---------------------------------------------------------------------------
// Exact / prefix / suffix / equal matchers
// ---------------------------------------------------------------------------

pub fn exact_match_naive(
    scoring: &Scoring,
    case_sensitive: bool,
    normalize: bool,
    forward: bool,
    text: &Chars,
    pattern: &[char],
    with_pos: bool,
    slab: Option<&mut Slab>,
) -> (MatchResult, Option<Vec<usize>>) {
    exact_match_inner(
        scoring,
        case_sensitive,
        normalize,
        forward,
        false,
        text,
        pattern,
        with_pos,
        slab,
    )
}

pub fn exact_match_boundary(
    scoring: &Scoring,
    case_sensitive: bool,
    normalize: bool,
    forward: bool,
    text: &Chars,
    pattern: &[char],
    with_pos: bool,
    slab: Option<&mut Slab>,
) -> (MatchResult, Option<Vec<usize>>) {
    exact_match_inner(
        scoring,
        case_sensitive,
        normalize,
        forward,
        true,
        text,
        pattern,
        with_pos,
        slab,
    )
}

#[allow(clippy::too_many_arguments)]
fn exact_match_inner(
    scoring: &Scoring,
    case_sensitive: bool,
    normalize: bool,
    forward: bool,
    boundary_check: bool,
    text: &Chars,
    pattern: &[char],
    _with_pos: bool,
    _slab: Option<&mut Slab>,
) -> (MatchResult, Option<Vec<usize>>) {
    if pattern.is_empty() {
        return (MatchResult { start: 0, end: 0, score: 0 }, None);
    }
    let len_runes = text.len();
    let len_pattern = pattern.len();
    if len_runes < len_pattern {
        return (MatchResult::NONE, None);
    }
    if fast_path_applicable(text) {
        let (min_opt, _) = ascii_fuzzy_index(text, pattern, case_sensitive);
        if min_opt.is_none() {
            return (MatchResult::NONE, None);
        }
    }

    let mut pidx = 0usize;
    let mut best_pos: Option<usize> = None;
    let mut bonus: i16 = 0;
    let mut bbonus: i16 = 0;
    let mut best_bonus: i16 = -1;

    let mut index = 0usize;
    while index < len_runes {
        let index_ = index_at(index, len_runes, forward);
        let raw = text.get(index_);
        let ch = fold(raw, case_sensitive, normalize);
        let pidx_ = index_at(pidx, len_pattern, forward);
        let pchar = pattern[pidx_];
        let mut ok = pchar == ch;
        if ok {
            if pidx_ == 0 {
                bonus = scoring.bonus_at(text, index_);
            }
            if boundary_check {
                if forward && pidx_ == 0 {
                    bbonus = bonus;
                } else if !forward && pidx_ == len_pattern - 1 {
                    bbonus = if index_ < len_runes - 1 {
                        scoring.bonus_at(text, index_ + 1)
                    } else {
                        scoring.bonus_boundary_white
                    };
                }
                ok = bbonus >= BONUS_BOUNDARY;
                if ok && pidx_ == 0 {
                    ok = index_ == 0
                        || scoring.char_class_of(text.get(index_ - 1)) <= CharClass::Delimiter;
                }
                if ok && pidx_ == len_pattern - 1 {
                    ok = index_ == len_runes - 1
                        || scoring.char_class_of(text.get(index_ + 1)) <= CharClass::Delimiter;
                }
            }
        }
        if ok {
            pidx += 1;
            if pidx == len_pattern {
                if bonus > best_bonus {
                    best_pos = Some(index);
                    best_bonus = bonus;
                }
                if bonus >= BONUS_BOUNDARY {
                    break;
                }
                // Restart scanning from just after where this match started.
                index = index.saturating_sub(pidx - 1);
                pidx = 0;
                bonus = 0;
            }
        } else {
            // Restart from one past the start of the failed attempt.
            index = index.saturating_sub(pidx);
            pidx = 0;
            bonus = 0;
        }
        index += 1;
    }

    let Some(best_pos) = best_pos else {
        return (MatchResult::NONE, None);
    };
    let (sidx, eidx) = if forward {
        (best_pos + 1 - len_pattern, best_pos + 1)
    } else {
        (
            len_runes - (best_pos + 1),
            len_runes - (best_pos + 1 - len_pattern),
        )
    };
    let score = if boundary_check {
        let mut score = best_bonus as i32;
        let mut deduct = (best_bonus - BONUS_BOUNDARY) as i32 + 1;
        if sidx > 0 && text.get(sidx - 1) == '_' {
            score -= deduct + 1;
            deduct = 1;
        }
        if eidx < len_runes && text.get(eidx) == '_' {
            score -= deduct;
        }
        score + (SCORE_MATCH as i32) * (len_pattern as i32)
            + (scoring.bonus_boundary_white as i32) * (len_pattern as i32 + 1)
    } else {
        calculate_score(
            scoring,
            case_sensitive,
            normalize,
            text,
            pattern,
            sidx,
            eidx,
            false,
        )
        .0
    };
    (
        MatchResult {
            start: sidx as i32,
            end: eidx as i32,
            score,
        },
        None,
    )
}

pub fn prefix_match(
    scoring: &Scoring,
    case_sensitive: bool,
    normalize: bool,
    _forward: bool,
    text: &Chars,
    pattern: &[char],
    _with_pos: bool,
    _slab: Option<&mut Slab>,
) -> (MatchResult, Option<Vec<usize>>) {
    if pattern.is_empty() {
        return (MatchResult { start: 0, end: 0, score: 0 }, None);
    }
    let trimmed_len = if pattern[0].is_whitespace() {
        0
    } else {
        text.leading_whitespaces()
    };
    if text.len().saturating_sub(trimmed_len) < pattern.len() {
        return (MatchResult::NONE, None);
    }
    for (idx, &p) in pattern.iter().enumerate() {
        let mut ch = text.get(trimmed_len + idx);
        if !case_sensitive {
            ch = to_lower(ch);
        }
        if normalize {
            ch = normalize_rune(ch);
        }
        if ch != p {
            return (MatchResult::NONE, None);
        }
    }
    let len_pattern = pattern.len();
    let (score, _) = calculate_score(
        scoring,
        case_sensitive,
        normalize,
        text,
        pattern,
        trimmed_len,
        trimmed_len + len_pattern,
        false,
    );
    (
        MatchResult {
            start: trimmed_len as i32,
            end: (trimmed_len + len_pattern) as i32,
            score,
        },
        None,
    )
}

pub fn suffix_match(
    scoring: &Scoring,
    case_sensitive: bool,
    normalize: bool,
    _forward: bool,
    text: &Chars,
    pattern: &[char],
    _with_pos: bool,
    _slab: Option<&mut Slab>,
) -> (MatchResult, Option<Vec<usize>>) {
    let len_runes = text.len();
    let trimmed_len = if pattern.is_empty()
        || !pattern[pattern.len() - 1].is_whitespace()
    {
        len_runes - text.trailing_whitespaces()
    } else {
        len_runes
    };
    if pattern.is_empty() {
        return (
            MatchResult {
                start: trimmed_len as i32,
                end: trimmed_len as i32,
                score: 0,
            },
            None,
        );
    }
    let diff = trimmed_len as isize - pattern.len() as isize;
    if diff < 0 {
        return (MatchResult::NONE, None);
    }
    let diff = diff as usize;
    for (idx, &p) in pattern.iter().enumerate() {
        let mut ch = text.get(idx + diff);
        if !case_sensitive {
            ch = to_lower(ch);
        }
        if normalize {
            ch = normalize_rune(ch);
        }
        if ch != p {
            return (MatchResult::NONE, None);
        }
    }
    let sidx = trimmed_len - pattern.len();
    let eidx = trimmed_len;
    let (score, _) = calculate_score(
        scoring,
        case_sensitive,
        normalize,
        text,
        pattern,
        sidx,
        eidx,
        false,
    );
    (
        MatchResult {
            start: sidx as i32,
            end: eidx as i32,
            score,
        },
        None,
    )
}

pub fn equal_match(
    scoring: &Scoring,
    case_sensitive: bool,
    normalize: bool,
    _forward: bool,
    text: &Chars,
    pattern: &[char],
    _with_pos: bool,
    _slab: Option<&mut Slab>,
) -> (MatchResult, Option<Vec<usize>>) {
    let len_pattern = pattern.len();
    if len_pattern == 0 {
        return (MatchResult::NONE, None);
    }
    let trimmed_len = if !pattern[0].is_whitespace() {
        text.leading_whitespaces()
    } else {
        0
    };
    let trimmed_end_len = if !pattern[len_pattern - 1].is_whitespace() {
        text.trailing_whitespaces()
    } else {
        0
    };
    if text.len() as isize - trimmed_len as isize - trimmed_end_len as isize
        != len_pattern as isize
    {
        return (MatchResult::NONE, None);
    }
    let runes = text.to_runes();
    let mut matched = true;
    if normalize {
        for (idx, &p) in pattern.iter().enumerate() {
            let mut c = runes[trimmed_len + idx];
            if !case_sensitive {
                c = to_lower(c);
            }
            if normalize_rune(p) != normalize_rune(c) {
                matched = false;
                break;
            }
        }
    } else {
        let slice: String = runes[trimmed_len..runes.len() - trimmed_end_len]
            .iter()
            .collect();
        let lhs = if !case_sensitive {
            slice.to_lowercase()
        } else {
            slice
        };
        let rhs: String = pattern.iter().collect();
        matched = lhs == rhs;
    }
    if matched {
        let bonus_white = scoring.bonus_boundary_white as i32;
        let score = (SCORE_MATCH as i32 + bonus_white) * len_pattern as i32
            + (BONUS_FIRST_CHAR_MULTIPLIER as i32 - 1) * bonus_white;
        return (
            MatchResult {
                start: trimmed_len as i32,
                end: (trimmed_len + len_pattern) as i32,
                score,
            },
            None,
        );
    }
    (MatchResult::NONE, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn index_byte_two_correctness() {
        assert_eq!(index_byte_two(b"", b'a', b'b'), None);
        assert_eq!(index_byte_two(b"a", b'a', b'b'), Some(0));
        assert_eq!(index_byte_two(b"b", b'a', b'b'), Some(0));
        assert_eq!(index_byte_two(b"xyz", b'a', b'b'), None);
        // First-of-either wins: `a` at 1 beats `b` at 3.
        assert_eq!(index_byte_two(b"xayzb", b'a', b'b'), Some(1));
        // Same byte twice — find first.
        assert_eq!(index_byte_two(b"xxax", b'a', b'a'), Some(2));
        // At boundaries.
        assert_eq!(index_byte_two(b"a___", b'a', b'b'), Some(0));
        assert_eq!(index_byte_two(b"___a", b'a', b'b'), Some(3));
    }

    #[test]
    fn last_index_byte_two_correctness() {
        assert_eq!(last_index_byte_two(b"", b'a', b'b'), None);
        assert_eq!(last_index_byte_two(b"axbxc", b'a', b'b'), Some(2));
        assert_eq!(last_index_byte_two(b"a___", b'a', b'b'), Some(0));
        assert_eq!(last_index_byte_two(b"___a", b'a', b'b'), Some(3));
        assert_eq!(last_index_byte_two(b"xyz", b'a', b'b'), None);
    }

    /// Confirm `index_byte_two` runs at SIMD speeds on this host.
    /// Floor is intentionally generous (0.3 GB/s) so the test passes
    /// on debug builds and slow CI runners; release builds typically
    /// hit 10–20 GB/s. Catches regressions if memchr stops being
    /// SIMD-accelerated entirely (a naive byte loop would be ~50
    /// MB/s — well below this floor).
    #[test]
    fn index_byte_two_is_simd_fast() {
        // 4 MiB of `x` plus a single needle near the end.
        let mut buf = vec![b'x'; 4 * 1024 * 1024];
        *buf.last_mut().unwrap() = b'z';
        // Warm the cache.
        let _ = index_byte_two(&buf, b'z', b'Z');
        let start = std::time::Instant::now();
        let runs = 32;
        for _ in 0..runs {
            let pos = index_byte_two(&buf, b'z', b'Z');
            assert_eq!(pos, Some(buf.len() - 1));
        }
        let elapsed = start.elapsed();
        let total_bytes = (buf.len() * runs) as f64;
        let gbs = total_bytes / elapsed.as_secs_f64() / 1e9;
        assert!(gbs > 0.3, "index_byte_two ran at {gbs:.2} GB/s — expected > 0.3");
    }
}

