//! `pluck` — fzf-compatible fuzzy finder CLI, with optional
//! `pluck-clap`-driven interactive mode.
//!
//! All CLI parsing + dispatch logic lives in [`pluck_tui::cli`]; this
//! main is a thin chooser between two entry styles:
//!
//! - **Interactive picker** when a trigger token (`interactive`,
//!   `--interactive`, `-i`) is in argv or `CLAP_TUI=1` is set in the
//!   env. `pluck-clap` walks our own `Cli` struct in a fuzzy picker;
//!   the resulting argv is dispatched the same way as a direct invocation.
//! - **Direct dispatch** otherwise — honours `PLUCK_DEFAULT_OPTS` via
//!   `parse_cli`.

use std::process::ExitCode;

use clap::Parser;

use pluck_tui::cli::{dispatch, parse_cli, Cli};

fn main() -> ExitCode {
    if pluck_clap::wants_interactive(std::env::args()) {
        // pluck-clap drives the picker over our own clap `Command`,
        // returns the assembled argv, we replay through clap.
        match pluck_clap::run(<Cli as clap::CommandFactory>::command()) {
            Ok(argv) => dispatch(Cli::parse_from(argv)),
            Err(pluck_clap::Error::Cancelled) => ExitCode::from(130),
            Err(e) => {
                eprintln!("pluck: {e}");
                ExitCode::from(2)
            }
        }
    } else {
        dispatch(parse_cli())
    }
}
