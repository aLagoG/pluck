//! End-to-end Matcher::scan_par_with_cache across a few query types
//! and corpus sizes. Mirrors what we've been measuring against fzf
//! ad-hoc — running this gives reproducible numbers we can track
//! over time.
//!
//! Run with `cargo bench --bench scan`.

use criterion::{black_box, criterion_group, criterion_main, BenchmarkId, Criterion};

use fuzzy_matcher::{ChunkCache, Matcher, MatcherOptions};

/// Deterministically generate `n` synthetic lines (8-60 chars each)
/// from the same alphabet fzf's path-like inputs use. Same shape as
/// the python script we used during dev.
fn make_corpus(n: usize) -> Vec<String> {
    // Tiny LCG for reproducibility without a dep.
    let mut state: u64 = 0x12345;
    let mut step = || {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (state >> 33) as u32
    };
    let alphabet: &[u8] =
        b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ/-._";
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        let len = 8 + (step() % 53) as usize;
        let mut s = String::with_capacity(len);
        for _ in 0..len {
            let i = (step() as usize) % alphabet.len();
            s.push(alphabet[i] as char);
        }
        out.push(s);
    }
    out
}

fn bench_scan(c: &mut Criterion) {
    // 10k vs 100k. 1M is too slow for `cargo bench`'s default sample
    // size; users wanting that should use the perf comparison script.
    let scenarios: &[(&str, &str)] = &[
        ("fuzzy_abc", "abc"),
        ("fuzzy_no_match", "xyzqq"),
        ("fuzzy_broad", "e"),
        ("AND", "abc def"),
        ("OR", "abc | def"),
    ];
    for &n in &[10_000usize, 100_000] {
        let corpus = make_corpus(n);
        let mut group = c.benchmark_group(format!("scan_{n}"));
        // Lower sample size for the bigger corpus; criterion's default
        // 100 samples × 1M items is a coffee break.
        if n >= 100_000 {
            group.sample_size(20);
        }
        for &(label, query) in scenarios {
            group.bench_with_input(BenchmarkId::new(label, query), &corpus, |b, corpus| {
                let m = Matcher::new(query, MatcherOptions::default());
                let cache = ChunkCache::new();
                b.iter(|| black_box(m.scan_par_with_cache(corpus, &cache)));
            });
        }
        group.finish();
    }
}

criterion_group!(benches, bench_scan);
criterion_main!(benches);
