//! Search-pattern parser.
//!
//! Mirrors `src/pattern.go` from upstream fzf, minus the chunk-cache,
//! `nth`-tokenization, and denylist plumbing — those concerns belong to
//! the engine that drives the matcher, not the matcher itself. What
//! lives here:
//!
//! - [`TermType`], [`Term`], [`TermSet`] — the parsed grammar.
//! - [`Pattern::parse`] — turns a query string into a [`Pattern`].
//! - [`Pattern::match_against`] — runs the pattern against one input.
//!
//! Query grammar (extended mode, the default):
//!
//! ```text
//!   foo          fuzzy match
//!   'foo         exact-substring match
//!   ''foo''      exact-boundary match (whole-word)
//!   ^foo         prefix match
//!   foo$         suffix match
//!   ^foo$        equal match
//!   !foo         negated exact match
//!   !'foo        negated fuzzy match
//!   foo bar      AND (both must match)
//!   foo | bar    OR  (either matches the slot)
//! ```

use crate::algo::{
    equal_match, exact_match_boundary, exact_match_naive, fuzzy_match_v1, fuzzy_match_v2,
    prefix_match, suffix_match, MatchFn,
};
use crate::chars::Chars;
use crate::normalize::normalize_runes;
use crate::score::Scoring;
use crate::slab::Slab;

/// How the matcher decides whether to honour the pattern's case.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaseMode {
    /// Always case-insensitive.
    Ignore,
    /// Always case-sensitive.
    Respect,
    /// Case-insensitive unless the query contains an uppercase character.
    Smart,
}

/// Choice of fuzzy algorithm.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FuzzyAlgo {
    V1,
    V2,
}

impl FuzzyAlgo {
    fn as_fn(self) -> MatchFn {
        match self {
            FuzzyAlgo::V1 => fuzzy_match_v1,
            FuzzyAlgo::V2 => fuzzy_match_v2,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TermType {
    Fuzzy,
    Exact,
    ExactBoundary,
    Prefix,
    Suffix,
    Equal,
}

#[derive(Debug, Clone)]
pub struct Term {
    pub typ: TermType,
    pub inv: bool,
    pub text: Vec<char>,
    pub case_sensitive: bool,
    pub normalize: bool,
}

pub type TermSet = Vec<Term>;

/// A parsed query, ready to be matched against many inputs.
#[derive(Debug, Clone)]
pub struct Pattern {
    fuzzy: bool,
    fuzzy_algo: FuzzyAlgo,
    extended: bool,
    forward: bool,
    with_pos: bool,
    text: String,
    term_sets: Vec<TermSet>,
    /// Only meaningful in non-extended mode.
    case_sensitive: bool,
    normalize_basic: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct PatternOptions {
    pub fuzzy: bool,
    pub fuzzy_algo: FuzzyAlgo,
    pub extended: bool,
    pub case_mode: CaseMode,
    pub normalize: bool,
    pub forward: bool,
    pub with_pos: bool,
}

impl Default for PatternOptions {
    fn default() -> Self {
        Self {
            fuzzy: true,
            fuzzy_algo: FuzzyAlgo::V2,
            extended: true,
            case_mode: CaseMode::Smart,
            normalize: false,
            forward: true,
            with_pos: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct PatternMatch {
    /// Sum of per-term scores.
    pub score: i32,
    /// `(start, end)` from the *first* matching term in each term set.
    /// In extended mode, one entry per AND clause. The sentinel
    /// [`NO_POSITION`] marks an AND-set satisfied solely by an
    /// inverted-no-match term — consumers that derive bounds from
    /// these (the renderer, sort tiebreaks, prefix translation) skip
    /// it via `b < e`.
    pub offsets: Vec<(i32, i32)>,
    /// Optional rune positions (only when `with_pos` was requested).
    pub positions: Option<Vec<usize>>,
}

/// Sentinel offset for an AND-set satisfied by an inverted-success
/// term (e.g. `!foo` where the input contains no `foo`). Carries no
/// real position; consumers skip it via `b < e` or an explicit
/// `< 0` guard before doing arithmetic on it.
pub const NO_POSITION: (i32, i32) = (-1, -1);

impl Pattern {
    /// Parse a query string into a `Pattern`.
    pub fn parse(query: &str, opts: PatternOptions) -> Self {
        let as_string = if opts.extended {
            trim_extended(query)
        } else {
            query.to_string()
        };

        let mut case_sensitive = true;
        let mut term_sets: Vec<TermSet> = Vec::new();
        let mut text_for_storage = as_string.clone();
        let mut normalize_basic = opts.normalize;

        if opts.extended {
            term_sets = parse_terms(opts.fuzzy, opts.case_mode, opts.normalize, &as_string);
        } else {
            let lower: String = as_string
                .chars()
                .flat_map(|c| c.to_lowercase())
                .collect();
            // Disable normalization for non-extended mode if the query
            // already differs from its normalized form (matches upstream).
            normalize_basic = opts.normalize
                && lower.chars().collect::<Vec<_>>()
                    == normalize_runes(&lower.chars().collect::<Vec<_>>());
            case_sensitive = match opts.case_mode {
                CaseMode::Respect => true,
                CaseMode::Ignore => false,
                CaseMode::Smart => lower != as_string,
            };
            if !case_sensitive {
                text_for_storage = lower;
            }
        }

        Self {
            fuzzy: opts.fuzzy,
            fuzzy_algo: opts.fuzzy_algo,
            extended: opts.extended,
            forward: opts.forward,
            with_pos: opts.with_pos,
            text: text_for_storage,
            term_sets,
            case_sensitive,
            normalize_basic,
        }
    }

    /// True if the pattern would match every input — i.e. nothing to filter on.
    pub fn is_empty(&self) -> bool {
        if self.extended {
            self.term_sets.is_empty()
        } else {
            self.text.is_empty()
        }
    }

    pub fn as_string(&self) -> &str {
        &self.text
    }

    /// Parsed AND-of-OR-of-Term, populated only in extended mode.
    pub fn term_sets(&self) -> &[TermSet] {
        &self.term_sets
    }

    /// Whether the pattern was built in extended mode.
    pub fn is_extended(&self) -> bool {
        self.extended
    }

    /// Whether the basic-mode pattern is case-sensitive (meaningless for
    /// extended mode, where case is decided per-term).
    pub fn is_case_sensitive(&self) -> bool {
        self.case_sensitive
    }

    /// True when the parsed pattern is exactly one non-inverted fuzzy
    /// term — the hot common case during interactive typing. Lets the
    /// matcher skip the AND/OR set-loop in `extended_match`.
    fn is_simple_fuzzy(&self) -> bool {
        if !self.extended || self.term_sets.len() != 1 {
            return false;
        }
        let set = &self.term_sets[0];
        if set.len() != 1 {
            return false;
        }
        let t = &set[0];
        !t.inv && matches!(t.typ, TermType::Fuzzy)
    }

    /// Build the chunk-cache key for this pattern, or `None` if the
    /// pattern can't be safely cached. Mirrors fzf's `buildCacheKey`:
    /// only single non-inverted Fuzzy/Exact terms in extended mode (or
    /// the whole text in non-extended mode) are eligible — inverted or
    /// OR-joined terms produce result sets that aren't strict subsets
    /// of any superquery, so they break the refinement invariant.
    pub fn cache_key(&self) -> Option<String> {
        if !self.extended {
            if self.text.is_empty() {
                return None;
            }
            return Some(self.text.clone());
        }
        let mut parts: Vec<String> = Vec::new();
        for set in &self.term_sets {
            // Only single-term AND-sets are cacheable: an OR with two
            // alternatives can't be reduced to one cached bitmap.
            if set.len() != 1 {
                return None;
            }
            let t = &set[0];
            if t.inv {
                return None;
            }
            let want = if self.fuzzy {
                TermType::Fuzzy
            } else {
                TermType::Exact
            };
            if t.typ != want {
                return None;
            }
            parts.push(t.text.iter().collect());
        }
        if parts.is_empty() {
            return None;
        }
        // Join with TAB so e.g. "foo\tbar" can never collide with the
        // legal query "foo bar" (TAB is rare in real queries).
        Some(parts.join("\t"))
    }

    /// Match the pattern against one input. Returns `None` for no match.
    pub fn match_against(
        &self,
        scoring: &Scoring,
        input: &Chars,
        slab: Option<&mut Slab>,
    ) -> Option<PatternMatch> {
        if self.is_empty() {
            return Some(PatternMatch {
                score: 0,
                offsets: Vec::new(),
                positions: if self.with_pos { Some(Vec::new()) } else { None },
            });
        }

        // Fast path: a single non-inverted fuzzy term in extended mode
        // is by far the common case during typing. Skip the per-set
        // bookkeeping and call the matcher directly.
        if self.extended && self.is_simple_fuzzy() {
            let term = &self.term_sets[0][0];
            let func = self.fuzzy_algo.as_fn();
            let (res, pos) = func(
                scoring,
                term.case_sensitive,
                term.normalize,
                self.forward,
                input,
                &term.text,
                self.with_pos,
                slab,
            );
            if res.start < 0 {
                return None;
            }
            return Some(PatternMatch {
                score: res.score,
                offsets: vec![(res.start, res.end)],
                positions: pos,
            });
        }

        if self.extended {
            self.extended_match(scoring, input, slab)
        } else {
            self.basic_match(scoring, input, slab)
        }
    }

    fn basic_match(
        &self,
        scoring: &Scoring,
        input: &Chars,
        slab: Option<&mut Slab>,
    ) -> Option<PatternMatch> {
        let pat: Vec<char> = self.text.chars().collect();
        let func: MatchFn = if self.fuzzy {
            self.fuzzy_algo.as_fn()
        } else {
            exact_match_naive
        };
        let (res, pos) = func(
            scoring,
            self.case_sensitive,
            self.normalize_basic,
            self.forward,
            input,
            &pat,
            self.with_pos,
            slab,
        );
        if res.start < 0 {
            return None;
        }
        Some(PatternMatch {
            score: res.score,
            offsets: vec![(res.start, res.end)],
            positions: pos,
        })
    }

    fn extended_match(
        &self,
        scoring: &Scoring,
        input: &Chars,
        mut slab: Option<&mut Slab>,
    ) -> Option<PatternMatch> {
        let mut offsets = Vec::with_capacity(self.term_sets.len());
        let mut total_score = 0i32;
        let mut all_pos: Option<Vec<usize>> = if self.with_pos { Some(Vec::new()) } else { None };

        for set in &self.term_sets {
            let mut matched = false;
            let mut offset = (0i32, 0i32);
            let mut current_score = 0i32;

            for term in set {
                let func = proc_fn(term.typ, self.fuzzy_algo);
                // Re-borrow the slab fresh per call: each term needs it
                // mutably, and Rust won't let us hold one borrow across
                // the loop.
                let (res, pos) = func(
                    scoring,
                    term.case_sensitive,
                    term.normalize,
                    self.forward,
                    input,
                    &term.text,
                    self.with_pos,
                    slab.as_deref_mut(),
                );
                if res.start >= 0 {
                    if term.inv {
                        // Negated term matched ⇒ AND-set fails — but per
                        // upstream we just continue to the next term in
                        // the OR-set instead of breaking out.
                        continue;
                    }
                    matched = true;
                    offset = (res.start, res.end);
                    current_score = res.score;
                    if let Some(all) = all_pos.as_mut() {
                        if let Some(p) = pos {
                            all.extend(p);
                        } else {
                            for idx in res.start..res.end {
                                all.push(idx as usize);
                            }
                        }
                    }
                    break;
                } else if term.inv {
                    // Negated term did not match ⇒ AND-set is
                    // satisfied by this term alone (with score 0).
                    // `NO_POSITION` is the sentinel; consumers skip
                    // it instead of treating it as a real position.
                    matched = true;
                    offset = NO_POSITION;
                    current_score = 0;
                    continue;
                }
            }

            if matched {
                offsets.push(offset);
                total_score = total_score.saturating_add(current_score);
            } else {
                // One AND clause failed entirely ⇒ no match.
                return None;
            }
        }

        Some(PatternMatch {
            score: total_score,
            offsets,
            positions: all_pos,
        })
    }
}

fn proc_fn(typ: TermType, fuzzy_algo: FuzzyAlgo) -> MatchFn {
    match typ {
        TermType::Fuzzy => fuzzy_algo.as_fn(),
        TermType::Equal => equal_match,
        TermType::Exact => exact_match_naive,
        TermType::ExactBoundary => exact_match_boundary,
        TermType::Prefix => prefix_match,
        TermType::Suffix => suffix_match,
    }
}

/// Strip leading whitespace and trailing *unescaped* whitespace, the
/// way `BuildPattern` does in extended mode.
fn trim_extended(query: &str) -> String {
    let s = query.trim_start_matches(' ');
    let mut s = s.to_string();
    // Drop trailing spaces unless they're escaped as `\ `.
    while s.ends_with(' ') && !s.ends_with("\\ ") {
        s.pop();
    }
    s
}

/// Tokenize and classify each whitespace-separated term in `str`.
fn parse_terms(
    fuzzy: bool,
    case_mode: CaseMode,
    normalize: bool,
    str_in: &str,
) -> Vec<TermSet> {
    // Replace escaped spaces with a sentinel tab so split-on-space
    // doesn't break them up. Restored after splitting.
    let escaped = str_in.replace("\\ ", "\t");
    let tokens: Vec<&str> = escaped.split(' ').filter(|t| !t.is_empty()).collect();

    let mut sets: Vec<TermSet> = Vec::new();
    let mut set: TermSet = Vec::new();
    let mut switch_set = false;
    let mut after_bar = false;

    for token in tokens {
        let mut typ = TermType::Fuzzy;
        let mut inv = false;
        let mut text = token.replace('\t', " ");
        let lower: String = text.chars().flat_map(|c| c.to_lowercase()).collect();
        let case_sensitive = match case_mode {
            CaseMode::Respect => true,
            CaseMode::Ignore => false,
            CaseMode::Smart => text != lower,
        };
        let normalize_term = normalize && {
            let lower_chars: Vec<char> = lower.chars().collect();
            normalize_runes(&lower_chars) == lower_chars
        };
        if !case_sensitive {
            text = lower;
        }
        if !fuzzy {
            typ = TermType::Exact;
        }

        // Bar (|) joins this term to the previous OR-set.
        if !set.is_empty() && !after_bar && text == "|" {
            switch_set = false;
            after_bar = true;
            continue;
        }
        after_bar = false;

        if let Some(rest) = text.strip_prefix('!') {
            inv = true;
            typ = TermType::Exact;
            text = rest.to_string();
        }

        if text != "$" && text.ends_with('$') {
            typ = TermType::Suffix;
            text.pop();
        }

        if text.chars().count() > 2 && text.starts_with('\'') && text.ends_with('\'') {
            typ = TermType::ExactBoundary;
            // Strip exactly one byte at each end (single ASCII quote).
            text = text[1..text.len() - 1].to_string();
        } else if let Some(rest) = text.strip_prefix('\'') {
            // Flip exactness — `'foo` means literal in fuzzy mode and
            // fuzzy in exact mode (mirrors upstream).
            typ = if fuzzy && !inv {
                TermType::Exact
            } else {
                TermType::Fuzzy
            };
            text = rest.to_string();
        } else if let Some(rest) = text.strip_prefix('^') {
            typ = if matches!(typ, TermType::Suffix) {
                TermType::Equal
            } else {
                TermType::Prefix
            };
            text = rest.to_string();
        }

        if !text.is_empty() {
            if switch_set {
                sets.push(std::mem::take(&mut set));
            }
            let mut text_runes: Vec<char> = text.chars().collect();
            if normalize_term {
                text_runes = normalize_runes(&text_runes);
            }
            set.push(Term {
                typ,
                inv,
                text: text_runes,
                case_sensitive,
                normalize: normalize_term,
            });
            switch_set = true;
        }
    }
    if !set.is_empty() {
        sets.push(set);
    }
    sets
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(s: &str) -> Vec<TermSet> {
        parse_terms(true, CaseMode::Smart, false, s)
    }

    #[test]
    fn single_fuzzy_term() {
        let sets = parse("foo");
        assert_eq!(sets.len(), 1);
        assert_eq!(sets[0].len(), 1);
        let t = &sets[0][0];
        assert_eq!(t.typ, TermType::Fuzzy);
        assert!(!t.inv);
        assert_eq!(t.text.iter().collect::<String>(), "foo");
    }

    #[test]
    fn type_sigils() {
        let sets = parse("'foo ^bar baz$ !qux ^name$ ''word''");
        let flat: Vec<&Term> = sets.iter().flat_map(|s| s.iter()).collect();
        assert_eq!(flat[0].typ, TermType::Exact); // 'foo (in fuzzy mode flips to exact)
        assert_eq!(flat[1].typ, TermType::Prefix);
        assert_eq!(flat[2].typ, TermType::Suffix);
        assert_eq!(flat[3].typ, TermType::Exact);
        assert!(flat[3].inv);
        assert_eq!(flat[4].typ, TermType::Equal);
        assert_eq!(flat[5].typ, TermType::ExactBoundary);
    }

    #[test]
    fn or_groups() {
        let sets = parse("foo bar | baz qux");
        // `foo` -> AND-set 1; `bar | baz` -> AND-set 2 with two terms;
        // `qux` -> AND-set 3.
        assert_eq!(sets.len(), 3);
        assert_eq!(sets[0].len(), 1);
        assert_eq!(sets[1].len(), 2);
        assert_eq!(sets[2].len(), 1);
        assert_eq!(sets[1][0].text.iter().collect::<String>(), "bar");
        assert_eq!(sets[1][1].text.iter().collect::<String>(), "baz");
    }

    #[test]
    fn escaped_spaces_stay_glued() {
        let sets = parse("foo\\ bar baz");
        assert_eq!(sets.len(), 2);
        assert_eq!(sets[0][0].text.iter().collect::<String>(), "foo bar");
        assert_eq!(sets[1][0].text.iter().collect::<String>(), "baz");
    }

    #[test]
    fn match_basic_fuzzy() {
        let p = Pattern::parse(
            "fb",
            PatternOptions {
                extended: false,
                ..Default::default()
            },
        );
        let s = Scoring::default();
        let chars = Chars::from_str("foobar");
        let m = p.match_against(&s, &chars, None).unwrap();
        assert!(m.score > 0);
        assert_eq!(m.offsets.len(), 1);
    }

    #[test]
    fn match_extended_and_or_negate() {
        let s = Scoring::default();
        // Need both "foo" AND ("bar" OR "baz") AND not "no"
        let p = Pattern::parse("foo bar | baz !no", PatternOptions::default());
        let yes = Chars::from_str("foo and baz here");
        let no_neg = Chars::from_str("foo and baz no");
        let no_or = Chars::from_str("foo here");
        let no_and = Chars::from_str("baz here");

        assert!(p.match_against(&s, &yes, None).is_some());
        assert!(p.match_against(&s, &no_neg, None).is_none());
        assert!(p.match_against(&s, &no_or, None).is_none());
        assert!(p.match_against(&s, &no_and, None).is_none());
    }

    #[test]
    fn cache_key_for_basic_mode_is_text() {
        let p = Pattern::parse(
            "FooBar",
            PatternOptions { extended: false, ..Default::default() },
        );
        // Smart-case: capitals → case-sensitive → text stored as-is.
        assert_eq!(p.cache_key().as_deref(), Some("FooBar"));
        let p2 = Pattern::parse(
            "",
            PatternOptions { extended: false, ..Default::default() },
        );
        // Empty pattern → not cacheable.
        assert!(p2.cache_key().is_none());
    }

    #[test]
    fn cache_key_for_extended_joins_terms_with_tab() {
        let p = Pattern::parse("foo bar baz", PatternOptions::default());
        assert_eq!(p.cache_key().as_deref(), Some("foo\tbar\tbaz"));
    }

    #[test]
    fn cache_key_uncacheable_with_inversion() {
        let p = Pattern::parse("foo !bar", PatternOptions::default());
        // Negated term breaks the refinement invariant.
        assert!(p.cache_key().is_none());
    }

    #[test]
    fn cache_key_uncacheable_with_or() {
        let p = Pattern::parse("foo | bar", PatternOptions::default());
        // OR-set with two alternatives can't reduce to one bitmap.
        assert!(p.cache_key().is_none());
    }

    #[test]
    fn cache_key_for_exact_in_non_fuzzy_mode() {
        let p = Pattern::parse(
            "abc def",
            PatternOptions { fuzzy: false, ..Default::default() },
        );
        // Both terms are Exact (not Fuzzy), still cacheable.
        assert_eq!(p.cache_key().as_deref(), Some("abc\tdef"));
    }

    #[test]
    fn cache_key_uncacheable_for_prefix_or_suffix() {
        // ^foo and bar$ are not Fuzzy/Exact terms, so they can't
        // refine — fzf treats them as uncacheable too.
        let p = Pattern::parse("^foo", PatternOptions::default());
        assert!(p.cache_key().is_none());
        let p = Pattern::parse("bar$", PatternOptions::default());
        assert!(p.cache_key().is_none());
    }

    #[test]
    fn empty_pattern_matches_anything() {
        let p = Pattern::parse("", PatternOptions::default());
        assert!(p.is_empty());
        let s = Scoring::default();
        let chars = Chars::from_str("anything");
        let m = p.match_against(&s, &chars, None).unwrap();
        assert_eq!(m.score, 0);
    }
}
