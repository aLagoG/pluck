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
