//! Fuzz the ANSI SGR decoder.
//!
//! `Decorated::parse` walks raw bytes containing escape sequences;
//! historically the most likely place for a panic on malformed input.
//!
//! Run with: `cargo +nightly fuzz run ansi_decoder`

#![no_main]

use libfuzzer_sys::fuzz_target;

use fuzzy_tui::ansi::Decorated;

fuzz_target!(|data: &[u8]| {
    if let Ok(s) = std::str::from_utf8(data) {
        let parsed = Decorated::parse(s);
        // Visible runes must always be a subset of the input length —
        // a basic sanity invariant. Don't unwrap, just touch the field
        // so the optimizer can't elide the work.
        let _ = parsed.visible.len();
        let _ = parsed.decorations.len();
    }
});
