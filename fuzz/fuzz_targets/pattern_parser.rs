//! Fuzz the extended-grammar pattern parser.
//!
//! Asserts that no input string — well-formed or not — causes
//! `Pattern::parse` to panic. We feed both UTF-8 and arbitrary bytes
//! (the latter via `String::from_utf8_lossy`) to widen coverage.
//!
//! Run with: `cargo +nightly fuzz run pattern_parser`

#![no_main]

use libfuzzer_sys::fuzz_target;

use fuzzy_matcher::{Pattern, PatternOptions};

fuzz_target!(|data: &[u8]| {
    // First branch: only feed valid UTF-8 — exercises the common path.
    if let Ok(s) = std::str::from_utf8(data) {
        let _ = Pattern::parse(s, PatternOptions::default());

        // Also try non-extended mode — a separate code path inside
        // the parser.
        let basic = PatternOptions { extended: false, ..PatternOptions::default() };
        let _ = Pattern::parse(s, basic);
    }

    // Second branch: lossy conversion — catches anything that mishandles
    // replacement characters or unusual UTF-8 boundaries.
    let lossy = String::from_utf8_lossy(data);
    let _ = Pattern::parse(&lossy, PatternOptions::default());
});
