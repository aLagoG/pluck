//! `fuzzy-tui` — fzf-compatible fuzzy finder CLI.
//!
//! Thin shim: every line of CLI parsing and dispatch logic lives in
//! `fuzzy_tui::cli` so external binaries (`fuzzy-tui-i`, future
//! embedders) can drive the same pipeline without re-deriving every
//! clap field.

fn main() -> std::process::ExitCode {
    fuzzy_tui::cli::dispatch(fuzzy_tui::cli::parse_cli())
}
