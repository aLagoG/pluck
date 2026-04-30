//! `fuzzy-tui-i` — interactive launcher for `fuzzy-tui`.
//!
//! Drops the user into clap-tui's fuzzy picker over `fuzzy-tui`'s
//! own CLI, then dispatches the assembled invocation through the
//! same code path as `fuzzy-tui`'s plain binary. Useful when you
//! don't remember the exact flag combination — pick from a list,
//! confirm, run.
//!
//! Same triggers as any clap-tui consumer:
//!
//!     fuzzy-tui-i interactive   # subcommand-style trigger
//!     fuzzy-tui-i --interactive
//!     fuzzy-tui-i -i
//!     CLAP_TUI=1 fuzzy-tui-i
//!
//! Without a trigger, runs as if it were `fuzzy-tui` directly:
//!
//!     ls /usr/bin | fuzzy-tui-i           # fall through to TUI
//!     fuzzy-tui-i --filter foo < list     # filter mode
//!
//! Why a separate binary instead of `fuzzy-tui --interactive`?
//! `clap-tui` already depends on `fuzzy-tui`'s library (for the
//! picker engine), so `fuzzy-tui` can't depend back on `clap-tui`
//! without introducing a crate cycle. A separate launcher avoids
//! the cycle and keeps the original `fuzzy-tui` binary minimal.

use std::process::ExitCode;

use fuzzy_tui::cli::{dispatch, Cli};

fn main() -> ExitCode {
    dispatch(clap_tui::parse::<Cli>())
}
