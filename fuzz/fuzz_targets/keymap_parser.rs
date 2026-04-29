//! Fuzz the keymap / `--bind` spec parser.
//!
//! Three entry points get exercised: `parse_key`, `parse_action`, and
//! the full `parse_bind_spec` (which combines them via a small
//! tokenizer). All three accept user input from the command line.
//!
//! Run with: `cargo +nightly fuzz run keymap_parser`

#![no_main]

use libfuzzer_sys::fuzz_target;

use fuzzy_tui::keymap::{parse_action, parse_bind_spec, parse_key};

fuzz_target!(|data: &[u8]| {
    if let Ok(s) = std::str::from_utf8(data) {
        let _ = parse_key(s);
        let _ = parse_action(s);
        let _ = parse_bind_spec(s);
    }
});
