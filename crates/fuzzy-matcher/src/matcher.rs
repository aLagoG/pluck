//! High-level façade around [`Pattern`] + [`Scoring`] + [`Slab`].
//!
//! This is the entry point most callers (CLI, future Python bindings)
//! should reach for. It bundles the parsed query, the scoring scheme,
//! and a per-thread scratch [`Slab`], so the caller doesn't need to
//! shepherd the lower-level pieces.

use crate::chars::Chars;
use crate::chunk_cache::{ChunkBitmap, ChunkCache, CHUNK_SIZE};
use crate::pattern::{Pattern, PatternMatch, PatternOptions};
use crate::score::{Scheme, Scoring};
use crate::slab::Slab;
use crate::tokenizer::{select_fields, tokenize, Delimiter, Range};

/// Configuration for a [`Matcher`]. Combines pattern parsing options
/// with the scoring scheme and (optional) field-selection state.
#[derive(Debug, Clone)]
pub struct MatcherOptions {
    pub pattern: PatternOptions,
    pub scheme: Scheme,
    /// How input lines are split into fields. Only consulted when
    /// `nth` is non-empty.
    pub delimiter: Delimiter,
    /// Field selection per `--nth`. Empty = match against the whole
    /// line, no tokenization performed.
    pub nth: Vec<Range>,
    /// `--phony` — when true, the matcher accepts every input with
    /// score 0 regardless of the query. Useful for `--bind`-driven
    /// UIs where the query is consumed elsewhere (e.g. live grep).
    pub phony: bool,
}

impl Default for MatcherOptions {
    fn default() -> Self {
        Self {
            pattern: PatternOptions::default(),
            scheme: Scheme::Default,
            delimiter: Delimiter::default(),
            nth: Vec::new(),
            phony: false,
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
                delimiter: Delimiter::default(),
                nth: Vec::new(),
                phony: false,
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
        self.opts.clone()
    }

    /// Re-parse the matcher with a new query string, reusing the
    /// existing scoring tables and scratch slab.
    pub fn set_query(&mut self, query: &str) {
        self.pattern = Pattern::parse(query, self.opts.pattern);
    }

    /// Match the pattern against one input; returns `None` for no match.
    pub fn match_str(&mut self, input: &str) -> Option<PatternMatch> {
        if self.opts.phony {
            return Some(phony_match());
        }
        if self.opts.nth.is_empty() {
            let chars = Chars::from_str(input);
            return self
                .pattern
                .match_against(&self.scoring, &chars, Some(&mut self.slab));
        }
        match_with_nth(
            &self.pattern,
            &self.scoring,
            &mut self.slab,
            &self.opts.delimiter,
            &self.opts.nth,
            input,
        )
    }

    /// Match the pattern against pre-built [`Chars`].
    pub fn match_chars(&mut self, input: &Chars) -> Option<PatternMatch> {
        if self.opts.phony {
            return Some(phony_match());
        }
        if self.opts.nth.is_empty() {
            return self
                .pattern
                .match_against(&self.scoring, input, Some(&mut self.slab));
        }
        // For nth-mode we need the original byte-string to retokenize,
        // so re-flatten the Chars. Cost is acceptable since callers
        // typically use match_str for stream input.
        let s = input.to_string();
        match_with_nth(
            &self.pattern,
            &self.scoring,
            &mut self.slab,
            &self.opts.delimiter,
            &self.opts.nth,
            &s,
        )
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
        let delimiter = &self.opts.delimiter;
        let nth = &self.opts.nth;
        let phony = self.opts.phony;
        let mut hits: Vec<(usize, crate::pattern::PatternMatch)> = inputs
            .par_iter()
            .enumerate()
            .filter_map(|(idx, item)| {
                with_thread_slab(|slab| {
                    match_one(pattern, scoring, slab, delimiter, nth, phony, item.as_ref())
                        .map(|m| (idx, m))
                })
            })
            .collect();
        hits.sort_by_key(|(idx, _)| *idx);
        hits
    }

    /// Like [`scan_par`](Self::scan_par) but consults a [`ChunkCache`]
    /// to skip items already filtered out by a refinement of an earlier
    /// query. Caller passes the same `cache` across calls — clear it
    /// whenever `inputs` changes (chunk indices wouldn't line up).
    pub fn scan_par_with_cache<I>(
        &self,
        inputs: &[I],
        cache: &ChunkCache,
    ) -> Vec<(usize, crate::pattern::PatternMatch)>
    where
        I: AsRef<str> + Sync,
    {
        use rayon::prelude::*;

        let pattern = &self.pattern;
        let scoring = &self.scoring;
        let delimiter = &self.opts.delimiter;
        let nth = &self.opts.nth;
        let phony = self.opts.phony;
        let key = pattern.cache_key();

        // Walk inputs in CHUNK_SIZE-sized slices and process each in
        // parallel. Within a chunk, consult the cache; for full chunks
        // store the resulting bitmap on the way out.
        let chunks: Vec<(usize, &[I])> = inputs.chunks(CHUNK_SIZE).enumerate().collect();
        let mut hits: Vec<(usize, crate::pattern::PatternMatch)> = chunks
            .par_iter()
            .flat_map_iter(|&(chunk_idx, chunk)| {
                let base = chunk_idx * CHUNK_SIZE;
                let chunk_size = chunk.len();
                let preset_mask = key.as_deref().and_then(|k| {
                    cache
                        .lookup(chunk_idx, k)
                        .or_else(|| cache.search_superset(chunk_idx, k))
                });
                let mut local_bitmap = ChunkBitmap::default();
                let mut matches: Vec<(usize, crate::pattern::PatternMatch)> = Vec::new();
                let mut match_count = 0usize;
                for (off, item) in chunk.iter().enumerate() {
                    if let Some(mask) = preset_mask.as_ref() {
                        if !mask.get(off) {
                            continue;
                        }
                    }
                    let m = with_thread_slab(|slab| {
                        match_one(pattern, scoring, slab, delimiter, nth, phony, item.as_ref())
                    });
                    if let Some(m) = m {
                        local_bitmap.set(off);
                        match_count += 1;
                        matches.push((base + off, m));
                    }
                }
                if let Some(k) = key.as_deref() {
                    cache.add(chunk_idx, chunk_size, k, local_bitmap, match_count);
                }
                matches.into_iter()
            })
            .collect();
        hits.sort_by_key(|(idx, _)| *idx);
        hits
    }
}

/// Single-call helper: dispatch to nth-aware matching when `nth` is
/// non-empty, else match against the whole line. Honours the `phony`
/// short-circuit before either path.
fn match_one(
    pattern: &Pattern,
    scoring: &Scoring,
    slab: &mut Slab,
    delimiter: &Delimiter,
    nth: &[Range],
    phony: bool,
    input: &str,
) -> Option<PatternMatch> {
    if phony {
        return Some(phony_match());
    }
    if nth.is_empty() {
        let chars = Chars::from_str(input);
        pattern.match_against(scoring, &chars, Some(slab))
    } else {
        match_with_nth(pattern, scoring, slab, delimiter, nth, input)
    }
}

/// The `(score=0, no offsets, no positions)` match returned for every
/// input when `--phony` is on.
fn phony_match() -> PatternMatch {
    PatternMatch {
        score: 0,
        offsets: Vec::new(),
        positions: None,
    }
}

/// Run the matcher per selected field and return the first hit.
/// Mirrors fzf's `pattern.iter` — first token to match wins, offsets
/// get translated by the token's prefix length.
fn match_with_nth(
    pattern: &Pattern,
    scoring: &Scoring,
    slab: &mut Slab,
    delimiter: &Delimiter,
    nth: &[Range],
    input: &str,
) -> Option<PatternMatch> {
    let tokens = tokenize(input, delimiter);
    let parts = select_fields(&tokens, nth);
    for part in parts {
        let chars = Chars::from_str(&part.text);
        if let Some(mut m) = pattern.match_against(scoring, &chars, Some(slab)) {
            // Translate offsets and rune positions into the *original*
            // line. The matcher returns rune indices into `part.text`;
            // we shift by the rune count of `input[..prefix_length]`,
            // not the byte count. ASCII prefix → byte len == rune
            // count, so skip the chars() walk on the common path.
            let prefix_bytes = &input.as_bytes()[..part.prefix_length];
            let prefix_runes = if prefix_bytes.is_ascii() {
                part.prefix_length as i32
            } else {
                input[..part.prefix_length].chars().count() as i32
            };
            for off in &mut m.offsets {
                // Skip the inverted-success sentinel; shifting it
                // would turn it into a real-looking position.
                if *off == crate::NO_POSITION {
                    continue;
                }
                off.0 += prefix_runes;
                off.1 += prefix_runes;
            }
            if let Some(pos) = m.positions.as_mut() {
                let prefix_runes_u = prefix_runes as usize;
                for p in pos {
                    *p += prefix_runes_u;
                }
            }
            return Some(m);
        }
    }
    None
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
    fn phony_returns_score_zero_for_everything() {
        let mut opts = MatcherOptions::default();
        opts.phony = true;
        let mut m = Matcher::new("nonexistent_query", opts);
        // Items that wouldn't normally match the query still match in phony mode.
        let hit = m.match_str("apple").unwrap();
        assert_eq!(hit.score, 0);
        assert!(hit.offsets.is_empty());
        assert!(hit.positions.is_none());
        assert!(m.match_str("banana").is_some());
    }

    #[test]
    fn set_query_swaps_pattern() {
        let mut m = Matcher::new("foo", MatcherOptions::default());
        assert!(m.match_str("foobar").is_some());
        m.set_query("baz");
        assert!(m.match_str("foobar").is_none());
        assert!(m.match_str("bazquux").is_some());
    }

    #[test]
    fn match_chars_agrees_with_match_str() {
        let mut m = Matcher::new("foo", MatcherOptions::default());
        let s = "foobar";
        let via_str = m.match_str(s).unwrap();
        let chars = crate::Chars::from_str(s);
        let via_chars = m.match_chars(&chars).unwrap();
        assert_eq!(via_str.score, via_chars.score);
        assert_eq!(via_str.offsets, via_chars.offsets);
    }

    #[test]
    fn empty_pattern_matches_everything() {
        let mut m = Matcher::new("", MatcherOptions::default());
        let lines = vec!["foo", "bar", "baz"];
        let hits = m.match_many(lines);
        assert_eq!(hits.len(), 3);
    }

    #[test]
    fn scan_par_with_cache_matches_uncached() {
        // 3 chunks worth of inputs to exercise multi-chunk parallel
        // dispatch and the cache add/lookup paths.
        let lines: Vec<String> = (0..(CHUNK_SIZE * 3))
            .map(|i| format!("item-{:05}-foo-bar", i))
            .collect();
        let cache = ChunkCache::new();
        let m = Matcher::new("foo", MatcherOptions::default());

        let serial: Vec<(usize, i32)> = m
            .scan_par(&lines)
            .into_iter()
            .map(|(i, h)| (i, h.score))
            .collect();
        let cached: Vec<(usize, i32)> = m
            .scan_par_with_cache(&lines, &cache)
            .into_iter()
            .map(|(i, h)| (i, h.score))
            .collect();
        assert_eq!(serial.len(), cached.len());
        assert_eq!(serial, cached);

        // Now run a *refinement* and confirm we still get the right
        // answer (but coming from a partially-cached path).
        let m2 = Matcher::new("foob", MatcherOptions::default());
        let serial2: Vec<(usize, i32)> = m2
            .scan_par(&lines)
            .into_iter()
            .map(|(i, h)| (i, h.score))
            .collect();
        let cached2: Vec<(usize, i32)> = m2
            .scan_par_with_cache(&lines, &cache)
            .into_iter()
            .map(|(i, h)| (i, h.score))
            .collect();
        assert_eq!(serial2, cached2);
    }

    #[test]
    fn nth_mode_translates_offsets_in_runes_not_bytes() {
        // Regression: prefix_length was added verbatim to rune-indexed
        // offsets, so any non-ASCII content before the matched field
        // produced wrong positions. Here `café` is 5 bytes / 4 runes;
        // the matched 'b' in the second comma-separated field starts at
        // rune index 5 (byte 6) of the original line.
        use crate::tokenizer::Delimiter;
        let opts = MatcherOptions {
            delimiter: Delimiter::Str(",".to_string()),
            nth: vec![crate::tokenizer::parse_range("2").unwrap()],
            ..MatcherOptions::default()
        };
        let mut m = Matcher::new("bar", opts);
        let res = m.match_str("café,bar").expect("should match");
        // First (and only) AND-set offset; rune indices.
        let (start, end) = res.offsets[0];
        assert_eq!(start, 5, "start should be rune index 5 (the 'b')");
        assert_eq!(end, 8, "end should be rune index 8 (one past 'r')");
    }

    #[test]
    fn nth_mode_skips_inverted_success_sentinel() {
        // Regression for the NO_POSITION sentinel: a query like `!zzz`
        // satisfies the AND-set via the inverted-no-match path. The
        // sentinel offset must not be shifted into a real-looking
        // position by the prefix translation.
        use crate::tokenizer::Delimiter;
        let opts = MatcherOptions {
            delimiter: Delimiter::Str(",".to_string()),
            nth: vec![crate::tokenizer::parse_range("2").unwrap()],
            ..MatcherOptions::default()
        };
        let mut m = Matcher::new("!zzz", opts);
        let res = m.match_str("café,bar").expect("should match (no zzz)");
        assert_eq!(
            res.offsets[0],
            crate::NO_POSITION,
            "sentinel must survive translation",
        );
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
