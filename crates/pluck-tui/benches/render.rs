//! Render-loop micro-benches.
//!
//! Drives `pluck_tui::tui::bench_api::render_once` against a matrix
//! of input shapes so we catch regressions from changes in the
//! per-row work (positions mapping, decoration replay, tab expansion,
//! Unicode width math, ANSI emission). The terminal isn't involved —
//! output goes to a byte sink.
//!
//! Run with `cargo bench -p pluck-tui --bench render`.

use criterion::{black_box, criterion_group, criterion_main, BenchmarkId, Criterion};

use pluck_tui::tui::{bench_api, InteractiveOptions};

// ---------------------------------------------------------------------------
// Synthetic input generators
// ---------------------------------------------------------------------------

/// Plain ASCII lines, ~50 cols, no separators or escapes. The
/// baseline shape — closest to raw `fzf <list>` usage.
fn plain(n: usize) -> Vec<String> {
    (0..n).map(|i| format!("entry-{i:06}-{}", "the_quick_brown_fox".repeat(2))).collect()
}

/// Two-column tabular, mimicking pluck-clap's subcommand picker.
/// `\t` is the column separator — exercises the tab-expansion +
/// position-mapping path that previously dropped highlights.
fn tabular_2col(n: usize) -> Vec<String> {
    (0..n)
        .map(|i| format!("subcmd-{i:04}\tdescription for subcommand number {i}"))
        .collect()
}

/// Three-column tabular, mimicking the args picker
/// (`label\t[req]/[opt]\thelp`). More tabs per row = more expansion
/// work.
fn tabular_3col(n: usize) -> Vec<String> {
    (0..n)
        .map(|i| {
            let tag = if i % 2 == 0 { "[req]" } else { "[opt]" };
            format!("--arg-{i:04}\t{tag}\thelp text for argument {i}")
        })
        .collect()
}

/// Wide-character input — CJK, ~50 cells per row but ~25 runes.
/// Exercises `unicode_width` paths in `truncate_to_width` and the
/// renderer's column accounting.
fn unicode_wide(n: usize) -> Vec<String> {
    let chunk = "你好世界東京の春一二三四五六七八";
    (0..n).map(|i| format!("{chunk}-{i:04}")).collect()
}

/// ANSI-decorated input — every row has SGR run pairs around chunks
/// of text. Exercises `Decorated::parse` + decoration-replay in the
/// renderer.
fn ansi_decorated(n: usize) -> Vec<String> {
    (0..n)
        .map(|i| {
            format!(
                "\x1b[31mred\x1b[0m \x1b[32;1mbold-green\x1b[0m item-{i:04} \x1b[2mdim\x1b[0m"
            )
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Bench driver
// ---------------------------------------------------------------------------

/// Build a `BenchState` for one scenario and time many `render_once`
/// calls against it. Each iteration clears the output sink to keep
/// allocator behaviour stable across runs.
fn bench_scenario(
    c: &mut Criterion,
    group_name: &str,
    inputs: Vec<String>,
    query: &str,
    opt_tweaks: impl FnOnce(&mut InteractiveOptions),
) {
    let n = inputs.len();
    let mut g = c.benchmark_group("render");
    let mut opts = InteractiveOptions::default();
    // Modest pane so truncation kicks in for long lines.
    opts.height = 24;
    opt_tweaks(&mut opts);
    let mut state = bench_api::make(inputs, opts, query);
    let mut sink: Vec<u8> = Vec::with_capacity(64 * 1024);
    g.bench_with_input(
        BenchmarkId::new(group_name, n),
        &(),
        |b, _| {
            b.iter(|| {
                sink.clear();
                // Fixed 100-col pane mimics a typical terminal width
                // and keeps the bench independent of the host's
                // actual window size.
                bench_api::render_once(black_box(&mut state), &mut sink, 100).unwrap();
            });
        },
    );
    g.finish();
}

fn bench_render(c: &mut Criterion) {
    // Vary list size to expose any per-line cost that scales badly.
    // Render only paints the visible window (~24 rows) but the
    // matcher runs over all inputs; both contribute to per-frame time.
    //
    // Queries are picked to match every row, so the highlight path
    // fires on every visible line — that's what we want to measure
    // (a no-match query would skip the highlight loop entirely and
    // give misleadingly fast numbers).
    for &n in &[100usize, 1_000, 10_000] {
        bench_scenario(c, "plain", plain(n), "fox", |_| {});
        bench_scenario(c, "tabular_2col", tabular_2col(n), "subcmd", |_| {});
        bench_scenario(c, "tabular_3col", tabular_3col(n), "arg", |_| {});
        bench_scenario(c, "unicode_wide", unicode_wide(n), "好", |_| {});
        bench_scenario(c, "ansi_decorated", ansi_decorated(n), "item", |o| {
            o.ansi = true;
        });
        // No-query — every row hits with `positions = None`. Isolates
        // the layout/glyph cost from the highlight cost.
        bench_scenario(c, "no_query", plain(n), "", |_| {});
        // highlight_line reverses the cursor row; useful for spotting
        // attribute-emit overhead in addition to the per-rune highlight.
        bench_scenario(c, "highlight_line", plain(n), "fox", |o| {
            o.highlight_line = true;
        });
    }
}

criterion_group!(benches, bench_render);
criterion_main!(benches);
