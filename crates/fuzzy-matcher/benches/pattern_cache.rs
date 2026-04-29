//! Mirrors fzf's `BenchmarkWithCache` (`src/pattern_test.go`):
//! incremental queries `s` → `se` → `ser` → `serv` → `servi` over
//! 100 chunks × 1024 paths, with and without the chunk cache.
//!
//! Run with `cargo bench --bench pattern_cache`.

use criterion::{black_box, criterion_group, criterion_main, Criterion};

use fuzzy_matcher::{ChunkCache, Matcher, MatcherOptions, CHUNK_SIZE};

const WORDS: &[&str] = &[
    "src/main/java/com/example/service/UserService.java",
    "src/test/java/com/example/service/UserServiceTest.java",
    "docs/api/reference/endpoints.md",
    "lib/internal/utils/string_helper.go",
    "pkg/server/http/handler/auth.go",
    "build/output/release/app.exe",
    "config/production/database.yml",
    "scripts/deploy/kubernetes/setup.sh",
    "vendor/github.com/junegunn/fzf/src/core.go",
    "node_modules/.cache/babel/transform.js",
];

fn build_inputs(num_chunks: usize) -> Vec<String> {
    let total = num_chunks * CHUNK_SIZE;
    (0..total).map(|i| WORDS[i % WORDS.len()].to_string()).collect()
}

fn bench_with_cache(c: &mut Criterion) {
    let inputs = build_inputs(100);
    let queries = ["s", "se", "ser", "serv", "servi"];

    let mut group = c.benchmark_group("pattern_with_cache");
    group.bench_function("cached", |b| {
        b.iter(|| {
            // Single cache shared across queries — mimics interactive
            // typing where each keystroke refines the prior.
            let cache = ChunkCache::new();
            for q in &queries {
                let m = Matcher::new(q, MatcherOptions::default());
                let _ = black_box(m.scan_par_with_cache(&inputs, &cache));
            }
        });
    });
    group.bench_function("uncached", |b| {
        b.iter(|| {
            // Fresh cache per query — never benefits from refinement.
            for q in &queries {
                let cache = ChunkCache::new();
                let m = Matcher::new(q, MatcherOptions::default());
                let _ = black_box(m.scan_par_with_cache(&inputs, &cache));
            }
        });
    });
    group.finish();
}

criterion_group!(benches, bench_with_cache);
criterion_main!(benches);
