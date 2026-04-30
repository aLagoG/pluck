//! Fuzzy matching primitives ported from `junegunn/fzf` (`src/algo`).
//!
//! The crate is intentionally library-only: it exposes the data types
//! ([`Chars`], [`Slab`], [`MatchResult`]) and the match functions
//! ([`fuzzy_match_v1`], [`fuzzy_match_v2`], [`exact_match_naive`],
//! [`prefix_match`], [`suffix_match`], [`equal_match`]). A higher-level
//! pattern parser, the CLI, and any future Python bindings are expected
//! to live in their own crates and call into this one.
//!
//! # Initialization
//!
//! Some scoring tables depend on a *scheme* (`"default"`, `"path"`, or
//! `"history"`). Call [`Scoring::init`] (or use [`Scoring::default()`])
//! before invoking the match functions; otherwise the bonus matrix is
//! empty and every match scores zero.

pub mod algo;
pub mod chars;
pub mod chunk_cache;
pub mod matcher;
pub mod normalize;
pub mod pattern;
pub mod score;
pub mod slab;
pub mod tiebreak;
pub mod tokenizer;

pub use algo::{
    equal_match, exact_match_boundary, exact_match_naive, fuzzy_match_v1, fuzzy_match_v2,
    prefix_match, suffix_match, MatchFn, MatchResult,
};
pub use chars::Chars;
pub use chunk_cache::{ChunkBitmap, ChunkCache, CHUNK_SIZE};
pub use matcher::{Matcher, MatcherOptions};
pub use pattern::{
    CaseMode, FuzzyAlgo, Pattern, PatternMatch, PatternOptions, Term, TermSet, TermType,
    NO_POSITION,
};
pub use score::{Scheme, Scoring};
pub use slab::Slab;
pub use tiebreak::{default_tiebreaks_for_scheme, sort_key, top_k_by, Tiebreak};
pub use tokenizer::{parse_range, parse_ranges, select_fields, tokenize, Delimiter, Range, Token};
