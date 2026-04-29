# Roadmap — gaps vs upstream fzf

What `junegunn/fzf` (we track v0.72.0 in `fzf-0.72.0/`) has that this
port still doesn't. Update this file when shipping a feature so the
commit history shows the gap closing.

**Legend**

- **★** — commonly used; missing it is noticeable to most users.
- Scope: **S** (under a day), **M** (1–3 days), **L** (a week-ish), **XL** (weeks).

## What's left

| Area | Feature | Scope | Notes |
|---|---|---|---|
| Cross-platform | Windows support | L | We use `/dev/tty` and POSIX patterns. crossterm runs on Windows but the file-handle code needs a `cfg(windows)` branch. |
| Niche | `--listen PORT` HTTP control server | M | Lets editors POST queries / commands to a running fuzzy-tui. |
| Perf | Profiling flags | S | fzf has Go-pprof-backed `--profile-cpu` / `--profile-mem`. Doesn't translate cleanly to Rust — users can use `cargo flamegraph` against the binary instead. |

## Performance status

We're now **faster than fzf 0.67 across every measured `--filter`
scenario** on a 1M-line corpus (best of 3 warm, release builds):

| 1M-line query     | ours    | fzf     | Δ      |
|-------------------|---------|---------|--------|
| `abc` (fuzzy)     | 0.13 s  | 0.15 s  | -13 %  |
| `abc` (exact)     | 0.04 s  | 0.05 s  | -20 %  |
| `^abc` (prefix)   | 0.03 s  | 0.05 s  | -40 %  |
| `abc def` (AND)   | 0.06 s  | 0.08 s  | -25 %  |
| `e` (broad)       | 0.45 s  | 0.53 s  | -15 %  |
| `zzzz` (no match) | 0.06 s  | 0.09 s  | -33 %  |

Optimisations shipped:

| | Status |
|---|---|
| SIMD `IndexByteTwo` | ✅ memchr2 (SSE2/AVX2/NEON) |
| Per-thread Slab pool | ✅ |
| Chunk cache + bitmap | ✅ |
| Streaming sort (top-K heap) | ✅ HIT_CAP=5000 in refresh_hits |
| ASCII fast-path skip on V1 | ✅ |
| Zero-copy input ingest in `--filter` | ✅ single `Vec<u8>` + `&str` spans |
| Borrowed `Chars<'a>` (no per-call alloc on ASCII) | ✅ Cow-backed Bytes storage |

Per-term chunk-cache bitmaps were on the roadmap but turned out not
to be a fzf advantage — fzf uses the same cache-key strategy we do
(joined cacheable terms + substring-refinement search). The 50 % AND
slowness I'd measured pre-optimisation was per-call dispatch, not
cache shape.

## Recommended next steps

- **Cross-platform:** Windows support is the single remaining
  architectural gap.
- **Editor integrations:** `--listen` would unlock vim / emacs / vscode
  pickers that drive fuzzy-tui externally — niche but high ceiling.

Everything else from the original gap list has shipped.

## Internal hardening — deferred from the deep-review pass

Issues surfaced during the codebase review that are real but not
worth blocking on. Pick them up when convenient.

- **Per-thread `Slab` never shrinks** (`crates/fuzzy-matcher/src/matcher.rs`,
  `slab.rs`). The `THREAD_SLAB` `thread_local!` only resizes upward
  in `ensure_v2`. One outsized line on a long-lived rayon worker
  pool keeps multi-MB buffers resident on every worker forever.
  Fix: cap the slab and fall back to per-call alloc above the cap,
  or expose `Slab::shrink_to(target)` and call it after each
  `scan_par_with_cache` if the high-water mark is far above the
  working set. Needs measurement to pick the cap.

- **`u16` truncation in `chars::trim_length` and `tiebreak::sort_key`**
  (`crates/fuzzy-matcher/src/chars.rs:217`, `tiebreak.rs`). `(N as
  usize - …) as u16` silently wraps when the trimmed line exceeds
  65 535 chars (huge log records, JSON blobs). Cached value drives
  tiebreaks → produces nonsense ordering. Fix: return `usize` from
  `trim_length` and saturate at the call sites with
  `u16::try_from(n).unwrap_or(u16::MAX)`. Touches a few hot paths
  so worth a dedicated bench check.

- **`read_command_lines` / `read_command_bytes` slurp entire stdout
  into RAM** (`crates/fuzzy-tui/src/input.rs:80-101`). `--cmd 'find /'`
  with `--sync` / `--filter` / `--tac` will OOM on large filesystems.
  The naive fix (`spawn` + `read_to_end` instead of `output()`)
  doesn't help in practice — both block on the same syscall and are
  equally Ctrl-C-able. Real fix is a refactor: feed lines into the
  matcher *as they arrive* in `--filter` mode rather than after
  collection. Significant work; defer until someone hits it.
