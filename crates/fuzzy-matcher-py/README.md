# fuzzy-matcher-py

Python bindings for [`fuzzy-matcher`](../fuzzy-matcher) — an
fzf-compatible fuzzy scorer written in Rust. Use it when you want
fzf's scoring/sorting inside a Python program (LSP-style pickers,
dataset filters, batch scoring) without shelling out to the CLI.

## Install

```bash
pip install maturin
cd crates/fuzzy-matcher-py
maturin develop --release
```

Or build a wheel:

```bash
maturin build --release
pip install target/wheels/*.whl
```

## Quickstart

```python
import fuzzy_matcher_py as fm

m = fm.Matcher("'main rs$")
for idx, match in m.scan(["src/main.rs", "src/lib.rs", "tests/main.go"]):
    print(match.score, idx)
```

## API

- `Matcher(query, *, algo, case, scheme, normalize, extended, with_pos)`
  — parses a query and matches it against single strings (`match_str`)
  or lists of strings in parallel (`scan`).
- `Pattern(query, ...)` — lower-level: parses + holds scoring tables
  and a scratch slab. Use when you want to drive matching one input
  at a time without the parallel scan overhead.
- `Match` — `(score, start, end, positions)` value type returned by
  both `Matcher` and `Pattern`.
- `sort_key(match, line, tiebreaks)` — composes the canonical fzf
  sort key for a match under a tiebreak chain. Smaller is better.
- `default_tiebreaks(scheme)` — the default tiebreak chain for a
  scoring scheme.

Tiebreaks: `chunk | length | pathname | begin | end`.
Schemes: `default | path | history`.
Algos: `v1 | v2`.
Case: `smart | ignore | respect`.
