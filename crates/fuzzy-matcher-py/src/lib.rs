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

/// A single match result.
#[pyclass]
struct Match {
    #[pyo3(get)]
    score: i32,
    #[pyo3(get)]
    start: i32,
    #[pyo3(get)]
    end: i32,
    #[pyo3(get)]
    positions: Option<Vec<usize>>,
}

#[pymethods]
impl Match {
    fn __repr__(&self) -> String {
        format!(
            "Match(score={}, start={}, end={}, positions={:?})",
            self.score, self.start, self.end, self.positions
        )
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
        let opts = fm::MatcherOptions {
            pattern: fm::PatternOptions {
                fuzzy: true,
                fuzzy_algo: parse_algo(algo)?,
                extended,
                case_mode: parse_case(case)?,
                normalize,
                forward: true,
                with_pos,
            },
            scheme: parse_scheme(scheme)?,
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
        self.inner.match_str(input).map(|m| Match {
            score: m.score,
            start: m.offsets.first().map_or(-1, |o| o.0),
            end: m.offsets.first().map_or(-1, |o| o.1),
            positions: m.positions,
        })
    }

    /// Score a list of lines in parallel. Returns a list of
    /// `(input_index, Match)` pairs in score order.
    fn scan<'py>(&self, py: Python<'py>, inputs: Vec<String>) -> Bound<'py, PyList> {
        let hits = self.inner.scan_par(&inputs);
        let result = PyList::empty_bound(py);
        for (idx, m) in hits {
            let m = Match {
                score: m.score,
                start: m.offsets.first().map_or(-1, |o| o.0),
                end: m.offsets.first().map_or(-1, |o| o.1),
                positions: m.positions,
            };
            let tuple = PyTuple::new_bound(py, &[idx.into_py(py), Py::new(py, m).unwrap().into_py(py)]);
            result.append(tuple).unwrap();
        }
        result
    }
}

#[pymodule]
fn fuzzy_matcher_py(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<Matcher>()?;
    m.add_class::<Match>()?;
    Ok(())
}
