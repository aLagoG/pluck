//! Python bindings for `fuzzy-matcher`.
//!
//! Build & install with [maturin](https://github.com/PyO3/maturin):
//!
//! ```text
//! cd crates/fuzzy-matcher-py
//! maturin develop --release
//! ```
//!
//! Or directly: `cargo build -p fuzzy-matcher-py --release` produces
//! `target/release/libfuzzy_matcher_py.{dylib,so}`, which you can rename
//! to `fuzzy_matcher_py.so` and import.
//!
//! From Python:
//!
//! ```python
//! import fuzzy_matcher_py as fm
//!
//! m = fm.Matcher("'main rs$")
//! for idx, score in m.scan(["src/main.rs", "src/lib.rs", "tests/main.go"]):
//!     print(score, idx)
//! ```

use pyo3::prelude::*;
use pyo3::types::{PyList, PyTuple};

use ::fuzzy_matcher as fm;

/// Scoring scheme: "default", "path", or "history".
fn parse_scheme(s: &str) -> PyResult<fm::Scheme> {
    Ok(match s.to_ascii_lowercase().as_str() {
        "default" => fm::Scheme::Default,
        "path" => fm::Scheme::Path,
        "history" => fm::Scheme::History,
        other => {
            return Err(pyo3::exceptions::PyValueError::new_err(format!(
                "unknown scheme {other:?}; expected default|path|history"
            )));
        }
    })
}

/// Case mode: "smart", "ignore", or "respect".
fn parse_case(s: &str) -> PyResult<fm::CaseMode> {
    Ok(match s.to_ascii_lowercase().as_str() {
        "smart" => fm::CaseMode::Smart,
        "ignore" => fm::CaseMode::Ignore,
        "respect" => fm::CaseMode::Respect,
        other => {
            return Err(pyo3::exceptions::PyValueError::new_err(format!(
                "unknown case {other:?}; expected smart|ignore|respect"
            )));
        }
    })
}

/// Algorithm: "v1" or "v2".
fn parse_algo(s: &str) -> PyResult<fm::FuzzyAlgo> {
    Ok(match s.to_ascii_lowercase().as_str() {
        "v1" => fm::FuzzyAlgo::V1,
        "v2" => fm::FuzzyAlgo::V2,
        other => {
            return Err(pyo3::exceptions::PyValueError::new_err(format!(
                "unknown algo {other:?}; expected v1|v2"
            )));
        }
    })
}

fn tiebreak_name(t: fm::Tiebreak) -> &'static str {
    match t {
        fm::Tiebreak::Chunk => "chunk",
        fm::Tiebreak::Length => "length",
        fm::Tiebreak::Pathname => "pathname",
        fm::Tiebreak::Begin => "begin",
        fm::Tiebreak::End => "end",
    }
}

fn parse_tiebreak(s: &str) -> PyResult<fm::Tiebreak> {
    Ok(match s.to_ascii_lowercase().as_str() {
        "chunk" => fm::Tiebreak::Chunk,
        "length" => fm::Tiebreak::Length,
        "pathname" => fm::Tiebreak::Pathname,
        "begin" => fm::Tiebreak::Begin,
        "end" => fm::Tiebreak::End,
        other => {
            return Err(pyo3::exceptions::PyValueError::new_err(format!(
                "unknown tiebreak {other:?}; expected chunk|length|pathname|begin|end"
            )));
        }
    })
}

fn build_pattern_opts(
    algo: &str,
    case: &str,
    normalize: bool,
    extended: bool,
    with_pos: bool,
) -> PyResult<fm::PatternOptions> {
    Ok(fm::PatternOptions {
        fuzzy: true,
        fuzzy_algo: parse_algo(algo)?,
        extended,
        case_mode: parse_case(case)?,
        normalize,
        forward: true,
        with_pos,
    })
}

/// A single match result.
///
/// `start`/`end` reflect the *first* matched term's offsets (the
/// common single-term case). For extended-mode queries with multiple
/// AND clauses, every clause's offsets are also available via
/// `offsets` — needed by `sort_key` to derive Chunk/Begin/End/Pathname
/// tiebreaks correctly.
#[pyclass]
struct Match {
    #[pyo3(get)]
    score: i32,
    #[pyo3(get)]
    start: i32,
    #[pyo3(get)]
    end: i32,
    #[pyo3(get)]
    offsets: Vec<(i32, i32)>,
    #[pyo3(get)]
    positions: Option<Vec<usize>>,
}

#[pymethods]
impl Match {
    fn __repr__(&self) -> String {
        format!(
            "Match(score={}, start={}, end={}, offsets={:?}, positions={:?})",
            self.score, self.start, self.end, self.offsets, self.positions
        )
    }
}

fn pattern_match_to_match(m: fm::PatternMatch) -> Match {
    let (start, end) = m.offsets.first().copied().unwrap_or(fm::NO_POSITION);
    Match {
        score: m.score,
        start,
        end,
        offsets: m.offsets,
        positions: m.positions,
    }
}

/// Stateful matcher — owns a parsed pattern, scoring tables, and a
/// per-thread scratch slab.
#[pyclass]
struct Matcher {
    inner: fm::Matcher,
}

#[pymethods]
impl Matcher {
    /// Build a matcher.
    ///
    /// Args:
    ///   query: search pattern (extended-mode by default).
    ///   algo: "v1" or "v2" (default "v2").
    ///   case: "smart", "ignore", or "respect" (default "smart").
    ///   scheme: "default", "path", or "history" (default "default").
    ///   normalize: strip diacritics before matching.
    ///   extended: enable fzf's extended pattern syntax.
    ///   with_pos: include rune positions in match results.
    #[new]
    #[pyo3(signature = (
        query,
        algo = "v2",
        case = "smart",
        scheme = "default",
        normalize = false,
        extended = true,
        with_pos = false,
    ))]
    fn new(
        query: &str,
        algo: &str,
        case: &str,
        scheme: &str,
        normalize: bool,
        extended: bool,
        with_pos: bool,
    ) -> PyResult<Self> {
        // Explicitly listing every field — instead of `..default()`
        // — makes the Rust compiler error if upstream adds a new
        // `MatcherOptions` field, forcing us to consciously decide
        // whether to expose it. The currently-defaulted fields are
        // CLI-mode niceties (`delimiter`/`nth` for `--nth` field
        // selection, `phony` for `--bind`-driven UIs) that don't
        // map cleanly to a per-call Python API.
        let opts = fm::MatcherOptions {
            pattern: build_pattern_opts(algo, case, normalize, extended, with_pos)?,
            scheme: parse_scheme(scheme)?,
            delimiter: fm::Delimiter::default(),
            nth: Vec::new(),
            phony: false,
        };
        Ok(Self {
            inner: fm::Matcher::new(query, opts),
        })
    }

    /// Replace the active query without rebuilding the scoring tables.
    fn set_query(&mut self, query: &str) {
        self.inner.set_query(query);
    }

    /// Score a single line. Returns `None` for no match.
    fn match_str(&mut self, input: &str) -> Option<Match> {
        self.inner.match_str(input).map(pattern_match_to_match)
    }

    /// Score a list of lines in parallel. Returns a list of
    /// `(input_index, Match)` pairs in score order. Releases the GIL
    /// during the parallel scan so other Python threads can run.
    fn scan<'py>(
        &self,
        py: Python<'py>,
        inputs: Vec<String>,
    ) -> PyResult<Bound<'py, PyList>> {
        // The matcher is rayon-parallel and CPU-bound; let other
        // Python threads do work while we crunch.
        let hits = py.allow_threads(|| self.inner.scan_par(&inputs));
        let result = PyList::empty_bound(py);
        for (idx, m) in hits {
            let m = pattern_match_to_match(m);
            let py_match = Py::new(py, m)?;
            let tuple = PyTuple::new_bound(py, &[idx.into_py(py), py_match.into_py(py)]);
            result.append(tuple)?;
        }
        Ok(result)
    }
}

/// Lower-level wrapper around the parsed pattern + scoring tables.
///
/// Use this when you want to drive matching yourself instead of going
/// through `Matcher.scan` (e.g. building a custom sort, reusing a
/// `Pattern` across many small batches, or pairing it with the sort_key
/// helper to compute custom orderings).
#[pyclass]
struct Pattern {
    pattern: fm::Pattern,
    scoring: fm::Scoring,
    slab: fm::Slab,
}

#[pymethods]
impl Pattern {
    /// Parse a query into a reusable pattern. Same options as Matcher.
    #[new]
    #[pyo3(signature = (
        query,
        algo = "v2",
        case = "smart",
        scheme = "default",
        normalize = false,
        extended = true,
        with_pos = false,
    ))]
    fn new(
        query: &str,
        algo: &str,
        case: &str,
        scheme: &str,
        normalize: bool,
        extended: bool,
        with_pos: bool,
    ) -> PyResult<Self> {
        let opts = build_pattern_opts(algo, case, normalize, extended, with_pos)?;
        Ok(Self {
            pattern: fm::Pattern::parse(query, opts),
            scoring: fm::Scoring::init(parse_scheme(scheme)?),
            slab: fm::Slab::default(),
        })
    }

    /// Match against one line. Returns `None` for no match.
    fn match_against(&mut self, input: &str) -> Option<Match> {
        let chars = fm::Chars::from_str(input);
        self.pattern
            .match_against(&self.scoring, &chars, Some(&mut self.slab))
            .map(pattern_match_to_match)
    }
}

/// Compose a sort key for a match under a tiebreak chain. Smaller is
/// better at every slot, so `sorted(matches, key=lambda m: sort_key(...))`
/// gives the right order.
///
/// Args:
///   match: a Match returned by Pattern or Matcher.
///   line: the input line that produced the match.
///   tiebreaks: list of tiebreak names (chunk|length|pathname|begin|end).
#[pyfunction]
#[pyo3(signature = (m, line, tiebreaks))]
fn sort_key(m: &Match, line: &str, tiebreaks: Vec<String>) -> PyResult<Vec<u16>> {
    let tbs: Vec<fm::Tiebreak> = tiebreaks
        .iter()
        .map(|s| parse_tiebreak(s))
        .collect::<PyResult<Vec<_>>>()?;
    // Reconstruct a PatternMatch enough for sort_key — only score and
    // offsets are read. We carry every clause's offsets (not just the
    // first) so multi-clause extended-mode matches sort like fzf does.
    let pm = fm::PatternMatch {
        score: m.score,
        offsets: m.offsets.clone(),
        positions: m.positions.clone(),
    };
    Ok(fm::sort_key(m.score, &pm, line, &tbs))
}

/// Default tiebreak chain for a scoring scheme — mirrors the Rust
/// `default_tiebreaks_for_scheme`.
#[pyfunction]
#[pyo3(signature = (scheme))]
fn default_tiebreaks(scheme: &str) -> PyResult<Vec<String>> {
    let tbs = fm::default_tiebreaks_for_scheme(parse_scheme(scheme)?);
    Ok(tbs.into_iter().map(tiebreak_name).map(String::from).collect())
}

#[pymodule]
fn fuzzy_matcher_py(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<Matcher>()?;
    m.add_class::<Pattern>()?;
    m.add_class::<Match>()?;
    m.add_function(wrap_pyfunction!(sort_key, m)?)?;
    m.add_function(wrap_pyfunction!(default_tiebreaks, m)?)?;
    // Scheme + Tiebreak are exposed as string enums — see
    // parse_scheme / parse_tiebreak. We deliberately don't expose
    // ChunkCache: it's an internal cache for `Matcher.scan` and the
    // bitmap API is too low-level to be useful from Python.
    Ok(())
}
