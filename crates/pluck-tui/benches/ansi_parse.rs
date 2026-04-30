//! Mirrors fzf's `BenchmarkNextAnsiEscapeSequence` plus a
//! comparison against a regex-based decode (the path fzf measured
//! against and beat). For us, `Decorated::parse` is a hand-written
//! state machine; the regex baseline lets us catch regressions.
//!
//! Run with `cargo bench --bench ansi_parse`.

use criterion::{black_box, criterion_group, criterion_main, Criterion, Throughput};

// Pull the ANSI module in directly so the bench doesn't need a
// public re-export from the binary crate. The cfg(test) block
// inside it isn't compiled here, so the import warning it would
// generate doesn't fire.
#[allow(dead_code, unused_imports)]
#[path = "../src/ansi.rs"]
mod ansi;
use ansi::Decorated;

/// Same shape as fzf's `ansiBenchmarkString` — a long line of plain
/// text peppered with SGR runs.
fn make_ansi_string() -> String {
    // Roughly 4 KiB total: alternating plain-text + SGR + reset.
    let chunk = "the quick brown fox jumps over the lazy dog ";
    let mut s = String::with_capacity(4096);
    for i in 0..40 {
        let color = 30 + (i % 8);
        s.push_str(&format!("\x1b[{};1m", color));
        s.push_str(chunk);
        s.push_str("\x1b[0m");
        s.push_str(chunk);
    }
    s
}

fn ansi_regex() -> regex::Regex {
    // Matches CSI sequences ending in any final byte (`m`, `J`, …).
    regex::Regex::new(r"\x1b\[[\x30-\x3f]*[\x20-\x2f]*[\x40-\x7e]").unwrap()
}

/// Apples-to-apples regex implementation of `Decorated::parse` for
/// the bench. Builds the same output struct so the comparison is
/// fair (both pay for visible-text copy + decoration allocation).
fn parse_with_regex(line: &str, re: &regex::Regex) -> ansi::Decorated {
    let mut out = ansi::Decorated::default();
    let mut last = 0usize;
    let mut visible_runes = 0usize;
    for m in re.find_iter(line) {
        if m.start() > last {
            let chunk = &line[last..m.start()];
            out.visible.push_str(chunk);
            visible_runes += if chunk.is_ascii() {
                chunk.len()
            } else {
                chunk.chars().count()
            };
        }
        if line[m.start()..m.end()].ends_with('m') {
            out.decorations
                .push((visible_runes, line[m.start()..m.end()].to_string()));
        }
        last = m.end();
    }
    if last < line.len() {
        out.visible.push_str(&line[last..]);
    }
    out
}

fn bench_decoder(c: &mut Criterion) {
    let s = make_ansi_string();

    let mut g = c.benchmark_group("ansi_parse");
    g.throughput(Throughput::Bytes(s.len() as u64));
    g.bench_function("hand_memchr", |b| {
        b.iter(|| Decorated::parse(black_box(&s)));
    });
    let re = ansi_regex();
    g.bench_function("regex_equivalent", |b| {
        b.iter(|| parse_with_regex(black_box(&s), &re));
    });
    g.finish();
}

criterion_group!(benches, bench_decoder);
criterion_main!(benches);
