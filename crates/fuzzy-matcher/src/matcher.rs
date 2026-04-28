//! High-level façade around [`Pattern`] + [`Scoring`] + [`Slab`].
//!
//! This is the entry point most callers (CLI, future Python bindings)
//! should reach for. It bundles the parsed query, the scoring scheme,
//! and a per-thread scratch [`Slab`], so the caller doesn't need to
//! shepherd the lower-level pieces.

use crate::chars::Chars;
use crate::pattern::{Pattern, PatternMatch, PatternOptions};
use crate::score::{Scheme, Scoring};
use crate::slab::Slab;

/// Configuration for a [`Matcher`]. Combines pattern parsing options
/// with the scoring scheme.
#[derive(Debug, Clone, Copy)]
pub struct MatcherOptions {
    pub pattern: PatternOptions,
    pub scheme: Scheme,
}

impl Default for MatcherOptions {
    fn default() -> Self {
        Self {
            pattern: PatternOptions::default(),
            scheme: Scheme::Default,
        }
    }
}

/// Parses a query and matches it against many inputs.
///
/// `Matcher` is `Send + Sync` only when nothing has been stored inside
/// it that isn't (the [`Slab`] is just `Vec<i16>` / `Vec<i32>`, both
/// of which are). Build one per worker thread for parallel scans.
#[derive(Debug, Clone)]
pub struct Matcher {
    pattern: Pattern,
    scoring: Scoring,
    slab: Slab,
    /// Remembered so callers can swap the query without restating
    /// every pattern/scheme option.
    opts: MatcherOptions,
}

impl Matcher {
    /// Build a matcher from a query string and options.
    pub fn new(query: &str, opts: MatcherOptions) -> Self {
        Self {
            pattern: Pattern::parse(query, opts.pattern),
            scoring: Scoring::init(opts.scheme),
            // Sized to comfortably hold ~max-pattern-length × ~typical
            // line width; any larger input forces V2 to fall back to
            // V1 instead of allocating fresh.
            slab: Slab::new(100 * 1024, 2048),
            opts,
        }
    }

    /// Build a matcher from an already-parsed [`Pattern`]. Useful when
    /// the caller wants to inspect or modify the pattern before use.
    pub fn from_pattern(pattern: Pattern, scheme: Scheme) -> Self {
        Self {
            pattern,
            scoring: Scoring::init(scheme),
            slab: Slab::new(100 * 1024, 2048),
            opts: MatcherOptions {
                pattern: PatternOptions::default(),
                scheme,
            },
        }
    }

    pub fn pattern(&self) -> &Pattern {
        &self.pattern
    }

    pub fn scoring(&self) -> &Scoring {
        &self.scoring
    }

    pub fn options(&self) -> MatcherOptions {
        self.opts
    }

    /// Re-parse the matcher with a new query string, reusing the
    /// existing scoring tables and scratch slab.
    pub fn set_query(&mut self, query: &str) {
        self.pattern = Pattern::parse(query, self.opts.pattern);
    }

    /// Match the pattern against one input; returns `None` for no match.
    pub fn match_str(&mut self, input: &str) -> Option<PatternMatch> {
        let chars = Chars::from_str(input);
        self.pattern
            .match_against(&self.scoring, &chars, Some(&mut self.slab))
    }

    /// Match the pattern against pre-built [`Chars`].
    pub fn match_chars(&mut self, input: &Chars) -> Option<PatternMatch> {
        self.pattern
            .match_against(&self.scoring, input, Some(&mut self.slab))
    }

    /// Stream `inputs` through the matcher, returning the surviving
    /// items along with their scores. Caller decides how to sort.
    pub fn match_many<I, S>(&mut self, inputs: I) -> Vec<(i32, S)>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut hits = Vec::new();
        for item in inputs {
            if let Some(m) = self.match_str(item.as_ref()) {
                hits.push((m.score, item));
            }
        }
        hits
    }

    /// Parallel scan over `inputs`. Each rayon worker uses a thread-
    /// local [`Slab`] (allocated lazily on first use) and borrows the
    /// matcher's pattern + scoring read-only — no per-worker matcher
    /// clone, no per-worker pattern reparse.
    ///
    /// Returns `(input_index, PatternMatch)` pairs in input-index order
    /// (sorted before return so `--no-sort` callers see the original
    /// stream order).
    pub fn scan_par<I>(&self, inputs: &[I]) -> Vec<(usize, crate::pattern::PatternMatch)>
    where
        I: AsRef<str> + Sync,
    {
        use rayon::prelude::*;
        let pattern = &self.pattern;
        let scoring = &self.scoring;
        let mut hits: Vec<(usize, crate::pattern::PatternMatch)> = inputs
            .par_iter()
            .enumerate()
            .filter_map(|(idx, item)| {
                let chars = crate::chars::Chars::from_str(item.as_ref());
                with_thread_slab(|slab| {
                    pattern
                        .match_against(scoring, &chars, Some(slab))
                        .map(|m| (idx, m))
                })
            })
            .collect();
        hits.sort_by_key(|(idx, _)| *idx);
        hits
    }
}

thread_local! {
    /// One scratch [`Slab`] per rayon worker thread. Lives for the
    /// lifetime of the thread, so the slab's internal `Vec`s grow
    /// once and stay grown.
    static THREAD_SLAB: std::cell::RefCell<Slab> = std::cell::RefCell::new(Slab::default());
}

/// Run `f` with a borrowed reference to the calling thread's [`Slab`].
fn with_thread_slab<R, F: FnOnce(&mut Slab) -> R>(f: F) -> R {
    THREAD_SLAB.with(|cell| f(&mut cell.borrow_mut()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn match_str_basic() {
        let mut m = Matcher::new("foo", MatcherOptions::default());
        assert!(m.match_str("a foo bar").is_some());
        assert!(m.match_str("nothing").is_none());
    }

    #[test]
    fn match_many_returns_scores() {
        let mut m = Matcher::new("ab", MatcherOptions::default());
        let lines = vec!["abracadabra", "xyz", "ab cd", "no match here"];
        let hits = m.match_many(lines);
        // "abracadabra" has ab; "ab cd" has ab; "no match here" doesn't
        // have a 'b' after any 'a' — V2 declines.
        assert_eq!(hits.len(), 2);
        for (score, _) in &hits {
            assert!(*score > 0);
        }
    }

    #[test]
    fn empty_pattern_matches_everything() {
        let mut m = Matcher::new("", MatcherOptions::default());
        let lines = vec!["foo", "bar", "baz"];
        let hits = m.match_many(lines);
        assert_eq!(hits.len(), 3);
    }

    #[test]
    fn scan_par_matches_serial() {
        // 5,000 lines is enough to cross rayon's split threshold while
        // still finishing quickly in CI.
        let lines: Vec<String> = (0..5000)
            .map(|i| format!("item-{:04}-foo-bar-baz-qux", i))
            .collect();
        let mut serial = Matcher::new("ifb", MatcherOptions::default());
        let parallel = Matcher::new("ifb", MatcherOptions::default());

        let mut want: Vec<(usize, i32)> = lines
            .iter()
            .enumerate()
            .filter_map(|(i, l)| serial.match_str(l).map(|m| (i, m.score)))
            .collect();
        let mut got: Vec<(usize, i32)> = parallel
            .scan_par(&lines)
            .into_iter()
            .map(|(i, m)| (i, m.score))
            .collect();

        want.sort();
        got.sort();
        assert_eq!(want, got);
        assert!(!want.is_empty());
    }
}
