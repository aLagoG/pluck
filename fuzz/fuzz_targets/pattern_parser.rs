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
    // For valid UTF-8, `from_utf8_lossy` returns `Cow::Borrowed`, so
    // the default-options path below covers both this case and the
    // invalid-bytes case. Here we only need to exercise the
    // *non-extended* code path, which the lossy branch doesn't.
    if let Ok(s) = std::str::from_utf8(data) {
        let basic = PatternOptions { extended: false, ..PatternOptions::default() };
        let _ = Pattern::parse(s, basic);
    }

    let lossy = String::from_utf8_lossy(data);
    let _ = Pattern::parse(&lossy, PatternOptions::default());
});
