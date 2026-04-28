# Roadmap — gaps vs upstream fzf

What `junegunn/fzf` (we track v0.72.0 in `fzf-0.72.0/`) has that this
port still doesn't. Update this file when shipping a feature so the
commit history shows the gap closing.

**Legend**

- **★** — commonly used; missing it is noticeable to most users.
- Scope: **S** (under a day), **M** (1–3 days), **L** (a week-ish), **XL** (weeks).

## Killer features

All shipped (`--preview`, `--bind`, `--expect`, `--history`).

## Display / layout polish

All shipped. Wide-char correctness covers truncation, prompt cursor,
and the (newly fixed) match-highlight overflow.

## Input sources

| Feature | Scope | What it is |
|---|---|---|
| Per-line streaming sort | M | Each input arrives, gets scored, and the result list is updated incrementally. We re-scan the whole list on each batch instead. Matters only on huge slow streams. |

(`--cmd`, `FUZZY_TUI_DEFAULT_COMMAND`, `--tac`, `--sync`, the built-in
walker, and live streaming all shipped.)

## Shell integration

All shipped (`--bash` / `--zsh` / `--fish` emit upstream's scripts
with `fzf` rewritten to `fuzzy-tui`).

## Cross-platform / robustness

| Feature | Scope | What it is |
|---|---|---|
| Windows support | L | We use `/dev/tty` and POSIX patterns. crossterm runs on Windows but the file-handle code needs a `cfg(windows)` branch. |

(`--tmux`, terminal resize, and Ctrl-Z suspend all shipped.)

## Niche / rare

| Feature | Scope |
|---|---|
| `--listen PORT` HTTP control server | M |
| `--phony` (don't actually filter — useful with `--bind`) | S |
| `--disabled` (start with matching off) | S |
| `--track` / `--no-track` (keep cursor on the same item across scans) | S |
| `--toggle-sort` action | S |
| Profiling flags (`--profile-cpu`, `--profile-mem`) | S |
| Terminal title control | S |

## Performance still on the table

| Feature | Scope | What it is |
|---|---|---|
| SIMD `IndexByteTwo` | M | fzf hand-rolled AMD64/ARM64 assembly for the case-insensitive byte search; we use `memchr2`, which is also SIMD on macOS but not equivalent. Probably <10% gap. |
| Streaming sort while scanning | M | We collect-then-sort; fzf's UI uses a heap so it can show top-N before the scan finishes. |
| Skip ASCII-fast-path on V1 | S | Currently V1 uses `ascii_fuzzy_index` even when the match is guaranteed; small win. |

## Recommended next steps

- **Cross-platform:** Windows support is the only major architectural
  hole left.
- **Niche but visible:** `--phony` and `--disabled` are tiny and let
  users build query-filter UIs (e.g. `git log` browsers) on top of
  `--bind`.
- **Perf polish:** the streaming sort would noticeably improve
  perceived latency on huge corpora.
