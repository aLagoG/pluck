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

| | Status |
|---|---|
| Parity with fzf on 100k-line bench | ✅ both 0.02 s warm |
| SIMD `IndexByteTwo` | ✅ memchr2 (SSE2/AVX2/NEON, ~5 % of fzf's hand-rolled ASM) |
| Streaming sort (top-K heap) | ✅ HIT_CAP=5000 in refresh_hits |
| ASCII fast-path skip on V1 | ✅ |
| Per-thread Slab pool | ✅ |
| Chunk cache + bitmap | ✅ |

## Recommended next steps

- **Cross-platform:** Windows support is the single remaining
  architectural gap.
- **Editor integrations:** `--listen` would unlock vim / emacs / vscode
  pickers that drive fuzzy-tui externally — niche but high ceiling.

Everything else from the original gap list has shipped.
