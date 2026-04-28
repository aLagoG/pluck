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
}
