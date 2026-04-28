//! Parity tests ported from upstream `src/algo/algo_test.go`.
//!
//! We reuse the same input/pattern/expected-score triples from the Go
//! suite. Each call goes through the public match function and we
//! compare against scores derived from the same scoring constants the
//! Rust port exposes — so any divergence between our scoring tables
//! and upstream's surfaces here.

use fuzzy_matcher::algo::{
    equal_match, exact_match_naive, fuzzy_match_v1, fuzzy_match_v2, prefix_match, suffix_match,
    MatchFn,
};
use fuzzy_matcher::score::{
    Scheme, Scoring, BONUS_BOUNDARY, BONUS_CAMEL_123, BONUS_CONSECUTIVE,
    BONUS_FIRST_CHAR_MULTIPLIER, BONUS_NON_WORD, SCORE_GAP_EXTENSION, SCORE_GAP_START,
    SCORE_MATCH,
};
use fuzzy_matcher::Chars;

// Convenience aliases so the test bodies read like the Go originals.
const SM: i32 = SCORE_MATCH as i32;
const GS: i32 = SCORE_GAP_START as i32;
const GE: i32 = SCORE_GAP_EXTENSION as i32;
const BB: i32 = BONUS_BOUNDARY as i32;
const BC: i32 = BONUS_CAMEL_123 as i32;
const BCS: i32 = BONUS_CONSECUTIVE as i32;
const BNW: i32 = BONUS_NON_WORD as i32;
const BFM: i32 = BONUS_FIRST_CHAR_MULTIPLIER as i32;

fn scoring() -> Scoring {
    Scoring::init(Scheme::Default)
}

fn bbw(s: &Scoring) -> i32 {
    s.bonus_boundary_white as i32
}
fn bbd(s: &Scoring) -> i32 {
    s.bonus_boundary_delimiter as i32
}

fn assert_match(
    fun: MatchFn,
    case_sensitive: bool,
    forward: bool,
    input: &str,
    pattern: &str,
    sidx: i32,
    eidx: i32,
    score: i32,
) {
    assert_match2(fun, case_sensitive, false, forward, input, pattern, sidx, eidx, score)
}

fn assert_match2(
    fun: MatchFn,
    case_sensitive: bool,
    normalize: bool,
    forward: bool,
    input: &str,
    pattern: &str,
    sidx: i32,
    eidx: i32,
    score: i32,
) {
    let pattern = if !case_sensitive {
        pattern.to_lowercase()
    } else {
        pattern.to_string()
    };
    let pat: Vec<char> = pattern.chars().collect();
    let s = scoring();
    let chars = Chars::from_str(input);
    let (res, pos) = fun(&s, case_sensitive, normalize, forward, &chars, &pat, true, None);

    let (start, end) = if let Some(mut pos) = pos.filter(|p| !p.is_empty()) {
        pos.sort_unstable();
        (*pos.first().unwrap() as i32, *pos.last().unwrap() as i32 + 1)
    } else {
        (res.start, res.end)
    };

    assert_eq!(
        start, sidx,
        "start: input={:?} pattern={:?}", input, pattern
    );
    assert_eq!(end, eidx, "end: input={:?} pattern={:?}", input, pattern);
    assert_eq!(
        res.score, score,
        "score: input={:?} pattern={:?}", input, pattern
    );
}

#[test]
fn fuzzy_match_v1_v2_parity() {
    let s = scoring();
    let bbw = bbw(&s);
    let bbd = bbd(&s);
    for fun in [fuzzy_match_v1 as MatchFn, fuzzy_match_v2 as MatchFn] {
        for forward in [true, false] {
            assert_match(
                fun, false, forward, "fooBarbaz1", "oBZ", 2, 9,
                SM * 3 + BC + GS + GE * 3,
            );
            assert_match(
                fun, false, forward, "foo bar baz", "fbb", 0, 9,
                SM * 3 + bbw * BFM + bbw * 2 + 2 * GS + 4 * GE,
            );
            assert_match(
                fun, false, forward, "/AutomatorDocument.icns", "rdoc", 9, 13,
                SM * 4 + BC + BCS * 2,
            );
            assert_match(
                fun, false, forward, "/man1/zshcompctl.1", "zshc", 6, 10,
                SM * 4 + bbd * BFM + bbd * 3,
            );
            assert_match(
                fun, false, forward, "/.oh-my-zsh/cache", "zshc", 8, 13,
                SM * 4 + BB * BFM + BB * 2 + GS + bbd,
            );
            assert_match(
                fun, false, forward, "ab0123 456", "12356", 3, 10,
                SM * 5 + BCS * 3 + GS + GE,
            );
            assert_match(
                fun, false, forward, "abc123 456", "12356", 3, 10,
                SM * 5 + BC * BFM + BC * 2 + BCS + GS + GE,
            );
            assert_match(
                fun, false, forward, "foo/bar/baz", "fbb", 0, 9,
                SM * 3 + bbw * BFM + bbd * 2 + 2 * GS + 4 * GE,
            );
            assert_match(
                fun, false, forward, "fooBarBaz", "fbb", 0, 7,
                SM * 3 + bbw * BFM + BC * 2 + 2 * GS + 2 * GE,
            );
            assert_match(
                fun, false, forward, "foo barbaz", "fbb", 0, 8,
                SM * 3 + bbw * BFM + bbw + GS * 2 + GE * 3,
            );
            assert_match(
                fun, false, forward, "fooBar Baz", "foob", 0, 4,
                SM * 4 + bbw * BFM + bbw * 3,
            );
            assert_match(
                fun, false, forward, "xFoo-Bar Baz", "foo-b", 1, 6,
                SM * 5 + BC * BFM + BC * 2 + BNW + BB,
            );

            assert_match(
                fun, true, forward, "fooBarbaz", "oBz", 2, 9,
                SM * 3 + BC + GS + GE * 3,
            );
            assert_match(
                fun, true, forward, "Foo/Bar/Baz", "FBB", 0, 9,
                SM * 3 + bbw * BFM + bbd * 2 + GS * 2 + GE * 4,
            );
            assert_match(
                fun, true, forward, "FooBarBaz", "FBB", 0, 7,
                SM * 3 + bbw * BFM + BC * 2 + GS * 2 + GE * 2,
            );
            assert_match(
                fun, true, forward, "FooBar Baz", "FooB", 0, 4,
                SM * 4 + bbw * BFM + bbw * 2 + std::cmp::max(BC, bbw),
            );

            // Consecutive bonus update.
            assert_match(fun, true, forward, "foo-bar", "o-ba", 2, 6, SM * 4 + BB * 3);

            // Non-matches.
            assert_match(fun, true, forward, "fooBarbaz", "oBZ", -1, -1, 0);
            assert_match(fun, true, forward, "Foo Bar Baz", "fbb", -1, -1, 0);
            assert_match(fun, true, forward, "fooBarbaz", "fooBarbazz", -1, -1, 0);
        }
    }
}

#[test]
fn fuzzy_match_backward_v1() {
    let s = scoring();
    let bbw = bbw(&s);
    assert_match(
        fuzzy_match_v1, false, true, "foobar fb", "fb", 0, 4,
        SM * 2 + bbw * BFM + GS + GE,
    );
    assert_match(
        fuzzy_match_v1, false, false, "foobar fb", "fb", 7, 9,
        SM * 2 + bbw * BFM + bbw,
    );
}

#[test]
fn exact_match_naive_cases() {
    let s = scoring();
    let bbd = bbd(&s);
    for forward in [true, false] {
        assert_match(exact_match_naive, true, forward, "fooBarbaz", "oBA", -1, -1, 0);
        assert_match(
            exact_match_naive, true, forward, "fooBarbaz", "fooBarbazz", -1, -1, 0,
        );

        assert_match(
            exact_match_naive, false, forward, "fooBarbaz", "oBA", 2, 5,
            SM * 3 + BC + BCS,
        );
        assert_match(
            exact_match_naive, false, forward, "/AutomatorDocument.icns", "rdoc", 9, 13,
            SM * 4 + BC + BCS * 2,
        );
        assert_match(
            exact_match_naive, false, forward, "/man1/zshcompctl.1", "zshc", 6, 10,
            SM * 4 + bbd * (BFM + 3),
        );
        assert_match(
            exact_match_naive, false, forward, "/.oh-my-zsh/cache", "zsh/c", 8, 13,
            SM * 5 + BB * (BFM + 3) + bbd,
        );
    }
}

#[test]
fn exact_match_naive_backward() {
    assert_match(
        exact_match_naive, false, true, "foobar foob", "oo", 1, 3,
        SM * 2 + BCS,
    );
    assert_match(
        exact_match_naive, false, false, "foobar foob", "oo", 8, 10,
        SM * 2 + BCS,
    );
}

#[test]
fn prefix_match_cases() {
    let s = scoring();
    let bbw = bbw(&s);
    let score = SM * 3 + bbw * BFM + bbw * 2;

    for forward in [true, false] {
        assert_match(prefix_match, true, forward, "fooBarbaz", "Foo", -1, -1, 0);
        assert_match(prefix_match, false, forward, "fooBarBaz", "baz", -1, -1, 0);
        assert_match(prefix_match, false, forward, "fooBarbaz", "Foo", 0, 3, score);
        assert_match(prefix_match, false, forward, "foOBarBaZ", "foo", 0, 3, score);
        assert_match(prefix_match, false, forward, "f-oBarbaz", "f-o", 0, 3, score);

        assert_match(prefix_match, false, forward, " fooBar", "foo", 1, 4, score);
        assert_match(prefix_match, false, forward, " fooBar", " fo", 0, 3, score);
        assert_match(prefix_match, false, forward, "     fo", "foo", -1, -1, 0);
    }
}

#[test]
fn suffix_match_cases() {
    let s = scoring();
    let bbw = bbw(&s);
    for forward in [true, false] {
        assert_match(suffix_match, true, forward, "fooBarbaz", "Baz", -1, -1, 0);
        assert_match(suffix_match, false, forward, "fooBarbaz", "Foo", -1, -1, 0);

        assert_match(
            suffix_match, false, forward, "fooBarbaz", "baz", 6, 9,
            SM * 3 + BCS * 2,
        );
        assert_match(
            suffix_match, false, forward, "fooBarBaZ", "baz", 6, 9,
            (SM + BC) * 3 + BC * (BFM - 1),
        );

        // Strip trailing whitespace from the input.
        assert_match(
            suffix_match, false, forward, "fooBarbaz ", "baz", 6, 9,
            SM * 3 + BCS * 2,
        );
        // Only when the pattern itself doesn't end with whitespace.
        assert_match(
            suffix_match, false, forward, "fooBarbaz ", "baz ", 6, 10,
            SM * 4 + BCS * 2 + bbw,
        );
    }
}

#[test]
fn empty_pattern() {
    for forward in [true, false] {
        assert_match(fuzzy_match_v1, true, forward, "foobar", "", 0, 0, 0);
        assert_match(fuzzy_match_v2, true, forward, "foobar", "", 0, 0, 0);
        assert_match(exact_match_naive, true, forward, "foobar", "", 0, 0, 0);
        assert_match(prefix_match, true, forward, "foobar", "", 0, 0, 0);
        assert_match(suffix_match, true, forward, "foobar", "", 6, 6, 0);
    }
}

#[test]
fn normalize_cases() {
    fn test(input: &str, pattern: &str, sidx: i32, eidx: i32, score: i32, funs: &[MatchFn]) {
        for fun in funs {
            assert_match2(*fun, false, true, true, input, pattern, sidx, eidx, score);
        }
    }
    test(
        "Só Danço Samba",
        "So",
        0,
        2,
        62,
        &[fuzzy_match_v1, fuzzy_match_v2, prefix_match, exact_match_naive],
    );
    test(
        "Só Danço Samba",
        "sodc",
        0,
        7,
        97,
        &[fuzzy_match_v1, fuzzy_match_v2],
    );
    test(
        "Danço",
        "danco",
        0,
        5,
        140,
        &[
            fuzzy_match_v1,
            fuzzy_match_v2,
            prefix_match,
            suffix_match,
            exact_match_naive,
            equal_match,
        ],
    );
}

#[test]
fn long_string_v2() {
    let mut bytes = vec![b'x'; u16::MAX as usize * 2];
    bytes[u16::MAX as usize] = b'z';
    let input = std::str::from_utf8(&bytes).unwrap();
    assert_match(
        fuzzy_match_v2,
        true,
        true,
        input,
        "zx",
        u16::MAX as i32,
        u16::MAX as i32 + 2,
        SM * 2 + BCS,
    );
}

#[test]
fn long_string_with_normalize_v1() {
    let mut bytes = vec![b'x'; 30000];
    let input = String::from_utf8_lossy(&bytes).into_owned() + " Minímal example";
    bytes.clear();
    assert_match2(
        fuzzy_match_v1, false, true, false, &input, "minim", 30001, 30006, 140,
    );
}
