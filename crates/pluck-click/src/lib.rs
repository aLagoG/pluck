//! PyO3 bindings — the picker engine + helpers exposed to Python.
//!
//! Three things live here:
//!
//! * `pick(items, **kw) -> PickerResult` — drive the pluck
//!   picker from Python. Mirrors `pluck_tui::tui::run` plus the
//!   most common `InteractiveOptions` knobs as keyword arguments.
//! * `walk_files(root, files=, dirs=, hidden=, follow=)` — front
//!   for `pluck_tui::input::walk_files` so Python can populate
//!   value-pickers for `Path`/`File` typed Click params.
//! * `shell_format(argv)` — bare-when-possible POSIX-shell quoting
//!   for the confirm-step preview. Mirrors `pluck-clap`'s
//!   `shell_quote_smart` so both Python and Rust hosts get the
//!   same paste-safe rendering.

use std::path::Path;

use pyo3::prelude::*;
use pyo3::types::PyList;

use pluck_tui::input::{walk_files as walk_files_rs, WalkerOpts};
use pluck_tui::tui::{
    self, BorderStyle, InteractiveOptions, Outcome, PreviewProvider, PreviewWindow, Theme,
};

// ---------------------------------------------------------------------------
// Picker
// ---------------------------------------------------------------------------

/// Outcome of one `pick(...)` call.
#[pyclass]
#[derive(Clone)]
struct PickerResult {
    /// Lines the user accepted: every Tab-marked item in mark order
    /// (multi-select), or the cursor item when not multi. Empty when
    /// `cancelled` is True.
    #[pyo3(get)]
    selected: Vec<String>,
    /// True when the user pressed Esc / Ctrl-C / Ctrl-Q.
    #[pyo3(get)]
    cancelled: bool,
    /// The final query text in the prompt at the moment of accept
    /// or cancel. Useful for callers that want to surface "no
    /// matches for `xyz`".
    #[pyo3(get)]
    query: String,
}

#[pymethods]
impl PickerResult {
    fn __repr__(&self) -> String {
        format!(
            "PickerResult(selected={:?}, cancelled={}, query={:?})",
            self.selected, self.cancelled, self.query,
        )
    }
}

/// Drive the fuzzy picker against `items`. Blocks until the user
/// accepts (Enter) or cancels (Esc). Releases the GIL while the
/// picker is running so other Python threads can do work.
///
/// The `preview` callback (if supplied) is called from the render
/// loop with the cursor item each time the cursor moves; the
/// returned string is shown in the preview pane verbatim. Keep it
/// fast — it runs synchronously inside the render path.
#[pyfunction]
#[pyo3(signature = (
    items,
    *,
    prompt = "> ",
    headers = None,
    multi = false,
    require_marks = false,
    locked = None,
    theme = "dark",
    height = 20,
    highlight_line = false,
    ansi = false,
    border = "none",
    preview = None,
))]
#[allow(clippy::too_many_arguments)]
fn pick(
    py: Python<'_>,
    items: Vec<String>,
    prompt: &str,
    headers: Option<Vec<String>>,
    multi: bool,
    require_marks: bool,
    locked: Option<Vec<usize>>,
    theme: &str,
    height: u16,
    highlight_line: bool,
    ansi: bool,
    border: &str,
    preview: Option<PyObject>,
) -> PyResult<PickerResult> {
    let opts = InteractiveOptions {
        prompt: prompt.to_string(),
        header_lines: headers.unwrap_or_default(),
        multi,
        require_marks,
        locked_marks: locked.unwrap_or_default(),
        theme: parse_theme(theme)?,
        height: height.max(4),
        highlight_line,
        ansi,
        border: parse_border(border)?,
        preview_provider: preview.map(wrap_preview_callable),
        // Sensible default: a 50% right-side preview pane when a
        // provider is supplied, ignored otherwise.
        preview_window: PreviewWindow::default(),
        ..InteractiveOptions::default()
    };
    // Picker is blocking + I/O-heavy; let other Python threads run
    // while we're waiting on the user.
    let outcome = py
        .allow_threads(|| tui::run(items, opts))
        .map_err(|e| pyo3::exceptions::PyIOError::new_err(format!("picker: {e}")))?;
    Ok(match outcome {
        Outcome::Selected { lines, query, .. } => PickerResult {
            selected: lines,
            cancelled: false,
            query,
        },
        Outcome::Cancelled { query } => PickerResult {
            selected: Vec::new(),
            cancelled: true,
            query,
        },
    })
}

/// Wrap a Python callable as a `PreviewProvider`. The closure
/// re-acquires the GIL on every call so the Python side can stay
/// idiomatic ("just write a function").
fn wrap_preview_callable(callable: PyObject) -> PreviewProvider {
    std::sync::Arc::new(move |item: &str| {
        Python::with_gil(|py| match callable.call1(py, (item,)) {
            Ok(ret) => ret.extract::<String>(py).unwrap_or_else(|_| {
                // Caller returned something non-string; surface a
                // visible note instead of silently rendering empty.
                "(preview returned non-string)".to_string()
            }),
            Err(e) => format!("(preview raised: {e})"),
        })
    })
}

// ---------------------------------------------------------------------------
// File walker
// ---------------------------------------------------------------------------

/// Walk `root` and return matching paths. Wrapper over
/// `pluck_tui::input::walk_files` so callers can populate value
/// pickers for `Path`/`File`-typed Click params without spawning
/// an external `find`.
#[pyfunction]
#[pyo3(signature = (root = ".", *, files = true, dirs = false, hidden = false, follow = false))]
fn walk_files(
    root: &str,
    files: bool,
    dirs: bool,
    hidden: bool,
    follow: bool,
) -> PyResult<Vec<String>> {
    walk_files_rs(
        Path::new(root),
        &WalkerOpts { file: files, dir: dirs, hidden, follow },
    )
    .map_err(|e| pyo3::exceptions::PyIOError::new_err(format!("walk: {e}")))
}

// ---------------------------------------------------------------------------
// Shell formatting
// ---------------------------------------------------------------------------

/// Render `argv` as a paste-safe POSIX-shell command. Tokens
/// composed entirely of safe characters are emitted bare; anything
/// else (whitespace, shell metacharacters, empty strings) gets
/// single-quoted via the same logic pluck-clap uses for its
/// confirm-step preview.
#[pyfunction]
fn shell_format(argv: Vec<String>) -> String {
    argv.iter()
        .map(|s| shell_quote_smart(s))
        .collect::<Vec<_>>()
        .join(" ")
}

fn shell_quote_smart(s: &str) -> String {
    if !s.is_empty() && s.chars().all(is_shell_safe) {
        s.to_string()
    } else {
        pluck_tui::tmux::sh_quote(s)
    }
}

fn is_shell_safe(c: char) -> bool {
    c.is_ascii_alphanumeric()
        || matches!(c, '_' | '-' | '+' | '.' | '/' | ':' | ',' | '=' | '@' | '%')
}

// ---------------------------------------------------------------------------
// Option parsing helpers
// ---------------------------------------------------------------------------

fn parse_theme(name: &str) -> PyResult<Theme> {
    Ok(match name.to_ascii_lowercase().as_str() {
        "dark" => Theme::DARK,
        "light" => Theme::LIGHT,
        "none" | "no-color" | "nocolor" => Theme::NO_COLOR,
        other => {
            return Err(pyo3::exceptions::PyValueError::new_err(format!(
                "unknown theme {other:?}; expected dark|light|no-color"
            )));
        }
    })
}

fn parse_border(name: &str) -> PyResult<BorderStyle> {
    Ok(match name.to_ascii_lowercase().as_str() {
        "none" => BorderStyle::None,
        "sharp" => BorderStyle::Sharp,
        "rounded" => BorderStyle::Rounded,
        "bold" => BorderStyle::Bold,
        "double" => BorderStyle::Double,
        other => {
            return Err(pyo3::exceptions::PyValueError::new_err(format!(
                "unknown border {other:?}; expected none|sharp|rounded|bold|double"
            )));
        }
    })
}

// ---------------------------------------------------------------------------
// Module init
// ---------------------------------------------------------------------------

#[pymodule]
fn pluck_click_native(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<PickerResult>()?;
    m.add_function(wrap_pyfunction!(pick, m)?)?;
    m.add_function(wrap_pyfunction!(walk_files, m)?)?;
    m.add_function(wrap_pyfunction!(shell_format, m)?)?;
    let _ = PyList::empty_bound; // keep the import alive for future use
    Ok(())
}
