//! Parity tests ported from upstream `src/pattern_test.go`.
//!
//! Only the parser-shape tests are ported. The cache, transform, and
//! bitmap tests require the surrounding engine (Chunk, ChunkCache,
//! Item, transformed) which we haven't ported yet.

use fuzzy_matcher::pattern::{CaseMode, FuzzyAlgo, Pattern, PatternOptions, TermType};
use fuzzy_matcher::{equal_match, exact_match_naive, Chars, Scoring};

fn opts_basic() -> PatternOptions {
    PatternOptions {
        fuzzy: true,
        fuzzy_algo: FuzzyAlgo::V2,
        extended: false,
        case_mode: CaseMode::Smart,
        normalize: false,
        forward: true,
        with_pos: false,
    }
}

fn opts_extended() -> PatternOptions {
    PatternOptions {
        extended: true,
        ..opts_basic()
    }
}

#[test]
fn parse_terms_extended() {
    let p = Pattern::parse(
        "aaa 'bbb ^ccc ddd$ !eee !'fff !^ggg !hhh$ | ^iii$ ^xxx | 'yyy | zzz$ | !ZZZ |",
        opts_extended(),
    );
    let sets = p.term_sets();
    assert_eq!(sets.len(), 9);

    let expected = [
        (TermType::Fuzzy, false),
        (TermType::Exact, false),
        (TermType::Prefix, false),
        (TermType::Suffix, false),
        (TermType::Exact, true),
        (TermType::Fuzzy, true),
        (TermType::Prefix, true),
        (TermType::Suffix, true),
    ];
    for (i, (typ, inv)) in expected.iter().enumerate() {
        let t = &sets[i][0];
        assert_eq!(t.typ, *typ, "set {} type", i);
        assert_eq!(t.inv, *inv, "set {} inv", i);
        assert_eq!(t.text.len(), 3, "set {} len", i);
    }

    assert_eq!(sets[7][1].typ, TermType::Equal);
    assert!(!sets[7][1].inv);

    assert_eq!(sets[8][0].typ, TermType::Prefix);
    assert!(!sets[8][0].inv);
    assert_eq!(sets[8][1].typ, TermType::Exact);
    assert!(!sets[8][1].inv);
    assert_eq!(sets[8][2].typ, TermType::Suffix);
    assert!(!sets[8][2].inv);
    assert_eq!(sets[8][3].typ, TermType::Exact);
    assert!(sets[8][3].inv);
}

#[test]
fn parse_terms_extended_exact() {
    let opts = PatternOptions {
        fuzzy: false,
        ..opts_extended()
    };
    let p = Pattern::parse("aaa 'bbb ^ccc ddd$ !eee !'fff !^ggg !hhh$", opts);
    let sets = p.term_sets();
    assert_eq!(sets.len(), 8);
    let expected = [
        (TermType::Exact, false),
        (TermType::Fuzzy, false), // 'bbb in non-fuzzy mode flips to Fuzzy
        (TermType::Prefix, false),
        (TermType::Suffix, false),
        (TermType::Exact, true),
        (TermType::Fuzzy, true),
        (TermType::Prefix, true),
        (TermType::Suffix, true),
    ];
    for (i, (typ, inv)) in expected.iter().enumerate() {
        let t = &sets[i][0];
        assert_eq!(t.typ, *typ, "set {} type", i);
        assert_eq!(t.inv, *inv, "set {} inv", i);
        assert_eq!(t.text.len(), 3, "set {} len", i);
    }
}

#[test]
fn parse_terms_empty_when_only_sigils() {
    let p = Pattern::parse("' ^ !' !^", opts_extended());
    assert!(p.term_sets().is_empty());
}

#[test]
fn exact_term_text_matches_input() {
    let p = Pattern::parse("'abc", opts_extended());
    let term = &p.term_sets()[0][0];
    let chars = Chars::from_str("aabbcc abc");
    let scoring = Scoring::default();
    let (res, pos) = exact_match_naive(
        &scoring,
        false,
        false,
        true,
        &chars,
        &term.text,
        true,
        None,
    );
    assert_eq!(res.start, 7);
    assert_eq!(res.end, 10);
    assert!(pos.is_none());
}

#[test]
fn equal_term_text_matches_input() {
    let p = Pattern::parse("^AbC$", opts_extended());
    let term = &p.term_sets()[0][0];
    let scoring = Scoring::default();
    let check = |input: &str, sidx: i32, eidx: i32| {
        let chars = Chars::from_str(input);
        let (res, pos) = equal_match(
            &scoring,
            true,
            false,
            true,
            &chars,
            &term.text,
            true,
            None,
        );
        assert_eq!(res.start, sidx, "input={:?}", input);
        assert_eq!(res.end, eidx, "input={:?}", input);
        assert!(pos.is_none());
    };
    check("ABC", -1, -1);
    check("AbC", 0, 3);
    check("AbC  ", 0, 3);
    check(" AbC ", 1, 4);
    check("  AbC", 2, 5);
}

#[test]
fn case_sensitivity_in_basic_mode() {
    let cases = [
        ("abc", CaseMode::Smart, "abc", false),
        ("Abc", CaseMode::Smart, "Abc", true),
        ("abc", CaseMode::Ignore, "abc", false),
        ("Abc", CaseMode::Ignore, "abc", false),
        ("abc", CaseMode::Respect, "abc", true),
        ("Abc", CaseMode::Respect, "Abc", true),
    ];
    for (q, mode, expected_text, expected_sens) in cases {
        let opts = PatternOptions {
            extended: false,
            case_mode: mode,
            ..opts_basic()
        };
        let p = Pattern::parse(q, opts);
        assert_eq!(p.as_string(), expected_text, "q={} mode={:?}", q, mode);
        assert_eq!(
            p.is_case_sensitive(),
            expected_sens,
            "q={} mode={:?}",
            q,
            mode
        );
    }
}
