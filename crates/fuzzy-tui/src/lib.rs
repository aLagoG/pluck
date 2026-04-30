//! Library facade for the `fuzzy-tui` binary.
//!
//! The crate primarily ships as a CLI (see `src/main.rs`), but its
//! parser modules are also exposed as a library so external test
//! harnesses (integration tests, fuzzers, future bindings) can reach
//! them without re-spawning the binary.
//!
//! Public modules are intentionally narrow — only the pieces that
//! parse untrusted input or are otherwise reusable in isolation.

pub mod ansi;
pub mod cli;
pub mod input;
pub mod keymap;
pub mod shell_scripts;
pub mod tmux;
pub mod tui;
