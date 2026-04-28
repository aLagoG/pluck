# Roadmap — gaps vs upstream fzf

What `junegunn/fzf` (we track v0.72.0 in `fzf-0.72.0/`) has that this
port still doesn't. Update this file when shipping a feature so the
commit history shows the gap closing.

**Legend**

- **★** — commonly used; missing it is noticeable to most users.
- Scope: **S** (under a day), **M** (1–3 days), **L** (a week-ish), **XL** (weeks).

## Killer features users will miss

| Feature | Scope | What it is |
|---|---|---|
| ★ `--history FILE` | M | Persistent query history. File I/O, Ctrl-N/P to walk it (conflicts with our list-cursor binding — would need rebinding). |

## Display / layout polish

All shipped. Remaining gap in this category: wide-char display widths
are wired up for the prompt cursor only — list-line truncation already
uses display columns, but per-rune highlight positions assume rune
width = column width. Fine for ASCII; visible glitches if the matched
runes inside a hit are wide. (Easy follow-up: track display-column
positions in the matcher's output and remap.)

## Input sources

| Feature | Scope | What it is |
|---|---|---|
| ★ `--cmd CMD` / `FZF_DEFAULT_COMMAND` | S | Run a shell command and use its stdout as input. Saves typing pipelines; fzf picks this up for empty stdin too. |
| `--tac` | S | Reverse input order (`history \| fzf --tac`). 3-line change. |
| Built-in walker | M | When stdin is a tty, fzf walks the filesystem itself (configurable via `--walker`). Replaces `find . \| fzf` for the common case. |
| `--sync` | S | Block until input is fully read before showing the UI. Useful for `--select-1` on large inputs. |
| Streaming input updates | M | We slurp stdin upfront; fzf shows results as they stream in. Matters for slow producers (`find` on big trees). |

## Shell integration

| Feature | Scope | What it is |
|---|---|---|
| ★ `--bash`, `--zsh`, `--fish` | S | Emit shell key-binding scripts (Ctrl-T file picker, Ctrl-R history search, Alt-C dir-change). Bundled as embedded strings in upstream's `main.go`. We'd port the `.bash`/`.zsh`/`.fish` scripts as-is and wire the flag. |
| Completion script | S | `fzf --bash` includes one. |
| `--man` | S | Print the man page. |

## Cross-platform / robustness

| Feature | Scope | What it is |
|---|---|---|
| Windows support | L | We use `/dev/tty` and POSIX-only patterns. crossterm runs on Windows but the file-handle code needs a `cfg(windows)` branch. |
| `--tmux [POS,SIZE]` | M | Render in a tmux popup. Detects `$TMUX`, spawns a popup window for itself. |
| Signal handling beyond `Drop` | S | Ctrl-Z (suspend) and SIGWINCH currently aren't handled gracefully. |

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
| Streaming sort while scanning | M | We collect-then-sort. fzf's UI uses a heap so it can show top-N before the scan finishes. |
| Skip ASCII-fast-path on V1 | S | Currently V1 uses `ascii_fuzzy_index` even when the match is guaranteed; small win. |

## Async preview (carved out from --preview)

The current `--preview` runs the shell command synchronously on every
cursor move. That's fine for fast commands (`echo`, `head`, `cat` on
small files) but stalls the UI between keystrokes for slow ones
(`bat` on big files, network calls, etc.). Fix: spawn in a background
thread + cancel-on-cursor-move + render whatever's been received so
far. Medium scope, would also enable `--preview-throttle`.

## Recommended next steps

- **Highest leverage for adoption:** shell integration scripts
  (`--bash`/`--zsh`/`--fish`) — small effort, this is how most people
  install fzf into their daily flow.
- **Most-asked remaining feature:** `--history` (interactive query
  recall). Now that `--bind` exists, the wiring is mostly file I/O
  plus a couple of new actions (`previous-history`, `next-history`).
- **Polish:** async preview rewrite — see above.
- **Cross-platform:** Windows support is the only major architectural
  hole left.
