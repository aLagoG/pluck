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
| ★ `--preview "CMD {}"` | XL | Side pane that runs `CMD` (with `{}` = cursor item) on every cursor move. The defining file-picker UX. Needs subprocess spawning with cancellation, viewport split, ANSI in the preview, refresh debouncing. |
| ★ `--bind KEY:ACTION[,...]` | L | Custom key map. Requires designing an action vocabulary (`up`, `accept`, `toggle-sort`, `change-prompt`, `execute`, …) and a bind-spec parser. Replaces our hardcoded handler. |
| ★ `--history FILE` | M | Persistent query history. File I/O, Ctrl-N/P to walk it (conflicts with our list-cursor binding — would need rebinding). |
| `--expect KEY[,...]` | S–M | Accept on extra keys; print which key was pressed before the selection. Lets shells branch on what the user pressed. |

## Display / layout polish

| Feature | Scope | What it is |
|---|---|---|
| ★ `--with-nth FIELDS` | M | Transform what's *shown* in the list (e.g. show only column 2). Different from `--nth` (which is match-only). Reuses our tokenizer + selector. |
| ★ Terminal resize handling | S–M | We currently snapshot terminal size at startup. fzf re-renders on `SIGWINCH`. |
| ★ Wide-char display widths | M | We count runes, not display columns. Emoji/CJK render two cells but we count one — cursor lands wrong. Pull in `unicode-width`, fix prompt + list rendering. |
| `--margin` / `--padding` | S | Whitespace around the pane. |
| `--border [STYLE]` | M | Draws a box around the pane (rounded, sharp, double, etc.). |
| `--border-label TEXT` | S | Text overlaid on the top border. |
| `--gap N` | S | Blank rows between items (visual breathing room). |
| `--ellipsis STR` | S | Truncation marker for long lines. |
| `--highlight-line` | S | Highlight the entire cursor row, not just the matched chars. |
| `--no-bold`, `--no-unicode` | S | Pure-ASCII / non-bold rendering for boring terminals. |
| Color tokens we don't have | M | We expose 6 tokens; fzf has ~30 (bg, gutter, label, separator, scrollbar, gap, query, disabled, fg+, bg+, hl+, …). |
| Mouse support | M | Click to select, scroll wheel, etc. crossterm gives us the events; we ignore them. |
| Tabstop expansion | S | `--tabstop N` controls how `\t` renders in the list. |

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

## Recommended next steps

- **Biggest user-facing gap:** `--preview`. The single feature people install fzf for.
- **Next biggest:** `--bind` — gates a lot of subsequent features (`--history` only shines when you can rebind Ctrl-R).
- **Ugliest correctness gap:** wide-char display widths (cursor lands wrong on CJK / emoji input).
- **Highest leverage for adoption:** shell integration scripts (`--bash`/`--zsh`/`--fish`) — small effort, this is how most people install fzf into their daily flow.
- **Cheapest follow-up to existing work:** `--with-nth` reuses everything from `--nth`.
