//! Fuzz the field-selection tokenizer.
//!
//! Splits the input into (range_spec, line) and exercises both the
//! `--nth` parser and the line tokenizer. The goal is to make sure
//! malformed delimiters or pathological line contents don't panic.
//!
//! Run with: `cargo +nightly fuzz run tokenizer`

#![no_main]

use libfuzzer_sys::fuzz_target;

use fuzzy_matcher::{parse_range, parse_ranges, select_fields, tokenize, Delimiter};

fuzz_target!(|data: &[u8]| {
    // Split on the first NUL: bytes before become the range spec,
    // bytes after become the line. Falls back to all-line if no NUL.
    let (range_bytes, line_bytes) = match data.iter().position(|&b| b == 0) {
        Some(idx) => (&data[..idx], &data[idx + 1..]),
        None => (&[][..], data),
    };

    let range_spec = String::from_utf8_lossy(range_bytes);
    let line = String::from_utf8_lossy(line_bytes);

    // `parse_range` and `parse_ranges` accept user input directly.
    let _ = parse_range(&range_spec);
    let nths = parse_ranges(&range_spec).unwrap_or_default();

    // Tokenize with the awk-whitespace default (most common in the wild).
    let toks = tokenize(&line, &Delimiter::AwkWhitespace);
    let _ = select_fields(&toks, &nths);

    // Also try a single-byte fixed delimiter to vary the code path.
    if let Some(&first) = line_bytes.first() {
        let delim_str = (first as char).to_string();
        let toks2 = tokenize(&line, &Delimiter::Str(delim_str));
        let _ = select_fields(&toks2, &nths);
    }
});
