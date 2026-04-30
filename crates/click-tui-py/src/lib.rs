//! Python bindings stub for `click-tui`.
//!
//! Currently a no-op `#[pymodule]` so the crate compiles + the
//! Python wheel installs cleanly. Real surface (Picker, walk_files,
//! shell_format, …) lands in phase 1 of `ROADMAP.md`.

use pyo3::prelude::*;

#[pymodule]
fn click_tui_native(_m: &Bound<'_, PyModule>) -> PyResult<()> {
    // Phase 1 will populate this with:
    //   _m.add_class::<Picker>()?;
    //   _m.add_class::<PreviewSource>()?;
    //   _m.add_function(wrap_pyfunction!(walk_files, _m)?)?;
    //   _m.add_function(wrap_pyfunction!(shell_format, _m)?)?;
    Ok(())
}
