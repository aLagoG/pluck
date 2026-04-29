# clap-tui — feature roadmap vs clap's introspection surface

What `clap` v4 lets us inspect on a `Command` / `Arg` / `ArgGroup`,
and what clap-tui currently does with each piece. Update this file
when shipping a feature so the diff shows the gap closing.

## Status legend

- ✅ — fully covered.
- 🟡 — partially covered (basic support; misses a sub-case).
- ❌ — not covered.

---

## Subcommand selection

| `Command` API | Status | Notes |
|---|---|---|
| `get_subcommands()` | ✅ | Recursive single-select picker; `is_hide_set` filtered. |
| `get_name()` / `get_display_name()` | ✅ | Display name shown; falls back to `name`. |
| `get_about()` | ✅ | Shown as the second column in the picker. |
| `get_long_about()` | ❌ | Could populate a preview pane on the right. |
| `get_aliases()` / `get_visible_aliases()` | ✅ | Visible aliases folded into matchable text as `name (alias1, alias2)`. |
| `get_short_flag()` / `get_long_flag()` | ❌ | `git --bare`-style flag-subcommands aren't recognised. |
| `get_before_help()` / `get_after_help()` | ❌ | Could surface in `header_lines` of the args picker. |
| `is_disable_help_subcommand_set()` | ✅ | The auto-injected `help` subcommand is filtered unconditionally. |
| `is_arg_required_else_help_set()` | ❌ | When set, we should never emit a leaf command with no args; today we may. |
| `is_no_binary_name_set()` | ✅ | Honored — argv skips the program name when set. |
| `get_display_order()` | ✅ | Subcommands sorted by display order in the picker. |

## Argument multi-select picker

| `Arg` API | Status | Notes |
|---|---|---|
| `get_arguments()` (whole list) | ✅ | Drives the multi-select. |
| `get_id()` | ✅ | Used for argv emission and matching marked rows back to args. |
| `is_required_set()` | ✅ | `[req]` tag + auto-include even if unmarked. |
| `is_hide_set()` | ✅ | Hidden args are filtered. |
| `is_hide_short_help_set()` / `is_hide_long_help_set()` | 🟡 | Not honored separately; today we either show the arg or hide it entirely via `is_hide_set`. |
| `get_help()` | ✅ | Third column of the picker. |
| `get_long_help()` | ❌ | Preview-pane candidate. |
| `get_help_heading()` | ❌ | Could group args under headings in the picker. |
| `get_display_order()` | ✅ | Args sorted by display order in the picker. |
| `get_aliases()` / `get_visible_aliases()` | ✅ | Long + short visible aliases folded into matchable text. |
| `get_short()` / `get_long()` | ✅ | `arg_flag_form` prefers `--long`, falls back to `-X`. |

## Argument value prompts

| `ArgAction` variant | Status | Notes |
|---|---|---|
| `Set` (free-form) | ✅ | Line editor; pre-fill hints from defaults/env shown in the prompt. |
| `Set` with `possible_values` | ✅ | Fuzzy single-select. |
| `Set` with `ValueHint::*Path` | ✅ | File walker rooted at config-supplied path (default `./`). See ValueHint table. |
| `Append` | ✅ | Loop until empty line; pre-fill hints honored. |
| `Count` | ✅ | Emits N copies of the flag. |
| `SetTrue` / `SetFalse` | ✅ | Emits the flag once. |
| `Help` / `HelpShort` / `HelpLong` / `Version` | ✅ | Filtered out (we never prompt for them). |

| `Arg` value-shaping API | Status | Notes |
|---|---|---|
| `get_possible_values()` | ✅ | Drives the enum picker. |
| `get_value_names()` | ✅ | Multi-value prompts use slot names from `value_names`. |
| `get_num_args()` | ✅ | Multi-value prompts loop `max_values()` times; empty-on-first-slot skips an optional arg. |
| `get_value_delimiter()` | ❌ | We never join values with the delimiter (`--items=a,b,c`). |
| `get_value_terminator()` | ❌ | Variadic positional with a stop-token isn't modelled. |
| `get_default_values()` | ✅ | Surfaced as `[default: X]` in the prompt; empty input lets clap apply the default. |
| `get_env()` | ✅ | Surfaced as `[env $VAR=resolved-value]` (or `[env $VAR]` if unset). |
| `get_value_parser()` | ❌ | No type echo (e.g. "(integer)"); no client-side validation. |
| `is_ignore_case_set()` | 🟡 | Fuzzy matching is case-insensitive by default in fuzzy-tui (`CaseMode::Smart`); we don't propagate the flag explicitly. |
| `is_allow_hyphen_values_set()` | 🟡 | Values are emitted verbatim, so this works in practice — we don't *enforce* anything. |
| `is_require_equals_set()` | ✅ | Emits `--name=value` (single token) instead of `--name value`. |
| `is_trailing_var_arg_set()` | ❌ | The "everything after this is verbatim" mode isn't recognised. |
| `is_last_set()` | ✅ | Args after `--` are placed correctly; we insert `--` before them. |
| `is_global_set()` | ✅ | Globals from ancestor commands are propagated to the leaf args picker. |
| `is_exclusive_set()` | 🟡 | Stderr warning when an exclusive arg is marked alongside others; not blocked. |

## ValueHint coverage

| `ValueHint` variant | Status | Notes |
|---|---|---|
| `Unknown` | ✅ | Falls through to free-form. |
| `Other` | ✅ | Same. |
| `AnyPath` | ✅ | Walker with files + dirs. |
| `FilePath` | ✅ | Walker with files only. |
| `DirPath` | ✅ | Walker with dirs only. |
| `ExecutablePath` | ✅ | Walker for files filtered by `mode & 0o111`. |
| `CommandName` | ✅ | Walks every dir in `$PATH` and presents executables. |
| `CommandString` / `CommandWithArguments` | ❌ | Free-form prompt with no completion. |
| `Username` | ✅ | Reads `/etc/passwd` and presents the first field of each non-comment line. |
| `Hostname` | ✅ | Reads `/etc/hosts` (alias columns) + `~/.ssh/known_hosts` (deduplicated, hashed entries skipped, brackets stripped). |
| `Url` | ❌ | Free-form. |
| `EmailAddress` | ❌ | Free-form. |

## Argument groups & constraints

| `ArgGroup` API | Status | Notes |
|---|---|---|
| `Command::get_groups()` | ✅ | Enumerated; required-single groups become picker entries. |
| `ArgGroup::get_args()` / `is_required_set()` / `is_multiple()` | ✅ | Required-single groups present as a single picker row that drives a nested single-select scoped to members. |
| `ArgGroup::conflicts_with` / `conflicts_with_all` | 🟡 | Surfaced as a stderr warning after multi-select; not blocked at toggle time (would require a fuzzy-tui constraint hook). |
| `ArgGroup::requires` / `requires_all` | ❌ | Marking arg A doesn't auto-include A's required dependencies. (No public getter on `Arg`.) |
| `Command::get_arg_conflicts_with(arg)` | ✅ | Drives the conflict warning. |

## Help & docs

| What | Status | Notes |
|---|---|---|
| Show `get_about` in subcommand picker | ✅ | |
| Show `get_help` in args multi-select | ✅ | |
| `[required; default: X; env $V=Y]` prefill hint | ✅ | Appended to every value prompt. |
| `--help` preview pane | ❌ | Could render `cmd.render_help()` (or `render_long_help()`) in fuzzy-tui's preview pane. |
| Cancel-back navigation | ❌ | Esc in the args picker aborts entirely; should bounce back to the subcommand picker. |
| Re-edit loop on parse failure | ✅ | `clap_tui::run_with_retry(cmd, cfg, parser)` re-enters the picker when clap rejects the assembled argv. |
| Recap before dispatch | ❌ | Could echo the assembled argv and require Enter to confirm. |

## Edge cases & parser modes

| Mode | Status | Notes |
|---|---|---|
| `Command::no_binary_name(true)` | ✅ | argv skips the program name when set. |
| `Command::propagate_version(true)` | n/a | Display-only, no action needed. |
| Hidden help subcommand (`disable_help_subcommand`) | ✅ | The `help` subcommand is filtered unconditionally. |
| Color / styling (`get_color()`, `get_styles()`) | 🟡 | We use the `Theme` from `Config`; no automatic mirroring of the host's `Styles`. |
| Async / streaming arg lists | n/a | No use case for clap. |

## UX / polish (no clap dep)

| Item | Status | Notes |
|---|---|---|
| Configurable trigger | ✅ | `clap_tui::wants_interactive(argv)` detects `--interactive` / `-i`. |
| Re-edit loop | ✅ | `run_with_retry` re-enters the picker on parse rejection. |
| History | ❌ | Persist last-chosen subcommand / args per program in `~/.cache/clap-tui/<program>.history`. |
| Walker root | ✅ | `Config::walker_root` (also `walker_hidden`, `walker_follow`). |
| Theming | ✅ | `Config::theme` plumbed through to every picker. |
| `derive(Interactive)` proc-macro | ❌ | Sugar over the runtime API; future work in its own crate. |
| Tests | 🟡 | 17 unit tests + 4 doc-tests on pure helpers; picker-driving paths still untested (need PTY mocking). |

---

## Recommended next batch

What's left worth doing next, ranked by correctness-per-effort:

1. **`get_value_delimiter()`** — small, fixes `--items=a,b,c` style.
2. **`render_help()` preview pane** — wire `cmd.render_help().to_string()` to fuzzy-tui's `preview_cmd` (write to a temp file and `cat`); makes the picker much more discoverable.
3. **`is_arg_required_else_help_set()`** — block accept on a leaf with zero args when this is set.
4. **Cancel-back navigation** — restructure `run_inner` from a linear walk to a small navigation stack so Esc pops one level.
5. **`get_aliases()` (hidden too)** — fold even hidden aliases into the matchable text so power-user shortcuts still work.
6. **History persistence** — needs path management + a small format; would let a power user just hit Enter to repeat the last invocation.
7. **`derive(Interactive)` proc-macro** — only worth doing if attribute hints (custom walker root per arg, etc.) become genuinely necessary.

The runtime API is now feature-complete for ~85 % of real-world clap CLIs.
