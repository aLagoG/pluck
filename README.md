# fuzzy_tui

A Rust port of [`junegunn/fzf`](https://github.com/junegunn/fzf) — split
into a reusable library crate and a thin CLI/TUI binary.

## Why two crates

```text
crates/
├── fuzzy-matcher/     # library: algorithms, parser, matcher facade
├── fuzzy-tui/         # binary: CLI flag parsing + interactive TUI
└── fuzzy-matcher-py/  # PyO3 bindings (excluded from default cargo build)
```

The library is intentionally UI-free so it can be reused — for example,
behind a Python binding (the original motivation for the split) or
inside another Rust application that needs fuzzy matching.

## What works today

### Algorithms (`fuzzy_matcher::algo`)
Direct ports of fzf's matchers, score-for-score compatible with the
upstream Go implementation:

- `fuzzy_match_v2` — the optimal Smith-Waterman variant
- `fuzzy_match_v1` — the fast greedy fuzzy match
- `exact_match_naive`, `exact_match_boundary`
- `prefix_match`, `suffix_match`, `equal_match`

The 10 cases from upstream `algo_test.go` all pass byte-for-byte.

### Pattern parser (`fuzzy_matcher::pattern`)
Extended-mode query language:

| Syntax        | Meaning                       |
| ------------- | ----------------------------- |
| `foo`         | fuzzy match                   |
| `'foo`        | exact-substring match         |
| `''foo''`     | exact-boundary (whole-word)   |
| `^foo`        | prefix match                  |
| `foo$`        | suffix match                  |
| `^foo$`       | equal match                   |
| `!foo`        | negated exact match           |
| `foo bar`     | AND                           |
| `foo \| bar`  | OR                            |
| `foo\ bar`    | escaped space (literal)       |

### Matcher façade (`fuzzy_matcher::Matcher`)
Bundles a parsed pattern, scoring tables, and a per-thread scratch
[`Slab`]. Exposes `match_str`, `match_chars`, `match_many`, and
`scan_par` (rayon-parallel).

### CLI flags
| Flag                           | Notes                               |
| ------------------------------ | ----------------------------------- |
| `-f`, `--filter QUERY`         | non-interactive mode (mirrors fzf)  |
| `-q`, `--query QUERY`          | initial interactive query           |
| `-1`, `--select-1`             | auto-accept on single match         |
| `-0`, `--exit-0`               | exit silently on no matches         |
| `--print-query`                | emit the final query first          |
| `-m`, `--multi`                | Tab to mark multiple                |
| `-e`, `--exact`                | treat all terms as exact            |
| `-x`, `--no-extended`          | turn off the extended syntax        |
| `--algo {v1,v2}`               | choose the fuzzy algorithm          |
| `--case {smart,ignore,respect}`| upstream-compatible smart-case      |
| `--scheme {default,path,history}` | scoring presets                  |
| `--tiebreak chunk,length,…`    | sort-key chain                      |
| `--normalize`                  | strip diacritics for matching       |
| `--no-sort`                    | preserve input order for matches    |
| `--show-score`                 | prefix output lines with the score  |
| `--highlight` / `--no-highlight` | force ANSI highlight on/off        |
| `--read0` / `--print0`         | NUL-delimited I/O                   |
| `--prompt STR`                 | replace `> ` prefix                 |
| `--header STR`                 | static header lines above the list  |
| `--reverse`                    | prompt-on-top layout                |

### Interactive TUI
- prompt + query buffer with cursor
- scrollable list of matches with score-based ordering
- inline highlighting of matched runes
- `Tab` / `Shift-Tab` to mark items in `--multi` mode
- `Up`/`Down` / `Ctrl-N`/`Ctrl-P` / `Ctrl-J`/`Ctrl-K` to navigate
- `Backspace` / `Ctrl-W` / `Ctrl-U` for query edits
- `Enter` to accept; `Esc` / `Ctrl-C/D/Q` to cancel

## What's deferred

The full gap analysis lives in [`ROADMAP.md`](ROADMAP.md), updated as
features ship. The headline misses today are:

- `--preview` (run a child command on the cursor item)
- `--bind` / custom key maps
- `--history` / persistent query history
- shell integration scripts (`--bash`/`--zsh`/`--fish`)
- wide-char display widths (CJK/emoji cursor placement)

The matcher is correct (output matches fzf-0.67.0 byte-for-byte on
tested inputs) and within ~2× of fzf's wall time on a 100k-line corpus.
The chunk-cache landed but the remaining gap is mostly fzf's hand-
rolled SIMD `IndexByteTwo` and a streaming sort.

## Build & test

```sh
cargo build --release
cargo test                        # unit + parity (fuzzy-matcher)
./target/release/fuzzy-tui --filter 'foo | bar' < some_file
```

## Benchmarks

Two layers:

**Criterion** harnesses in `crates/*/benches/` for hot-path units —
mirrors fzf's `Benchmark{IndexByteTwo,WithCache,NextAnsiEscapeSequence}`
plus an end-to-end matcher scan over synthetic 10k/100k corpora.

```sh
cargo bench                              # all four
cargo bench --bench index_byte_two       # SIMD memchr2 vs naive loop
cargo bench --bench pattern_cache        # cached vs uncached chunk cache
cargo bench --bench scan                 # Matcher::scan_par_with_cache
cargo bench --bench ansi_parse           # ANSI decoder vs regex baseline
```

**End-to-end script** at `bench/e2e.sh` for regression detection —
runs the actual binary under `/usr/bin/time -p`, side-by-side with
fzf if installed:

```sh
bench/e2e.sh                                       # print comparison
bench/e2e.sh --save bench/baseline-100k.txt        # snapshot a baseline
bench/e2e.sh --diff bench/baseline-100k.txt        # diff vs snapshot
BENCH_LINES=1000000 bench/e2e.sh                   # bigger corpus, less noise
```

Use the criterion benches to chase microsecond-scale changes
(allocation, dispatch). Use `e2e.sh` to verify a code change didn't
break the wall-time numbers users will actually feel — the committed
`bench/baseline-100k.txt` is the reference point.

## Library example (Rust)

```rust
use fuzzy_matcher::{Matcher, MatcherOptions};

let mut m = Matcher::new("'main rs$", MatcherOptions::default());
let lines = ["src/main.rs", "src/lib.rs", "tests/main.go"];
let hits = m.scan_par(&lines);
for (idx, hit) in hits {
    println!("score={} -> {}", hit.score, lines[idx]);
}
```

## Library example (Python)

```sh
cargo build -p fuzzy-matcher-py --release
cp target/release/libfuzzy_matcher_py.{dylib,so} fuzzy_matcher_py.so 2>/dev/null
```

```python
import fuzzy_matcher_py as fm

m = fm.Matcher("'main rs$", with_pos=True)
for idx, hit in m.scan(["src/main.rs", "src/lib.rs", "tests/main.go"]):
    print(idx, hit.score, hit.positions)
```

The `fuzzy-matcher-py` crate is excluded from the default workspace
build because it requires the Python toolchain. Build it explicitly
with `cargo build -p fuzzy-matcher-py` (or via `maturin develop` for
a proper wheel install).
