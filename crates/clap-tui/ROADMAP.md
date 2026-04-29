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
| `get_subcommands()` | ✅ | Recursive single-select picker. |
| `get_name()` / `get_display_name()` | ✅ | Display name shown; falls back to `name`. |
| `get_about()` | ✅ | Shown as the second column in the picker. |
| `get_long_about()` | ❌ | Could populate a preview pane on the right. |
| `get_aliases()` / `get_visible_aliases()` | ❌ | Aliases should be searchable; today only the canonical name is. |
| `get_short_flag()` / `get_long_flag()` | ❌ | `git --bare`-style flag-subcommands aren't recognised. |
| `get_before_help()` / `get_after_help()` | ❌ | Could surface in `header_lines` of the args picker. |
| `is_disable_help_subcommand_set()` | ❌ | Currently we always filter `help` / `version` in args, but we don't filter the `help` *subcommand* clap auto-injects. |
| `is_arg_required_else_help_set()` | ❌ | When set, we should never emit a leaf command with no args; today we may. |

## Argument multi-select picker

| `Arg` API | Status | Notes |
|---|---|---|
| `get_arguments()` (whole list) | ✅ | Drives the multi-select. |
| `get_id()` | ✅ | Used for argv emission and matching marked rows back to args. |
| `is_required_set()` | ✅ | `[req]` tag + auto-include even if unmarked. |
| `is_hide_set()` | ❌ | Hidden args still appear in the picker — should be filtered. |
| `is_hide_short_help_set()` / `is_hide_long_help_set()` | ❌ | Same. |
| `get_help()` | ✅ | Third column of the picker. |
| `get_long_help()` | ❌ | Preview-pane candidate. |
| `get_help_heading()` | ❌ | Could group args under headings in the picker. |
| `get_display_order()` | ❌ | Not respected; we use insertion order. |
| `get_aliases()` / `get_visible_aliases()` | ❌ | Aliases should be in the matchable text. |
| `get_short()` / `get_long()` | ✅ | `arg_flag_form` prefers `--long`, falls back to `-X`. |

## Argument value prompts

| `ArgAction` variant | Status | Notes |
|---|---|---|
| `Set` (free-form) | 🟡 | Line editor; ignores `value_parser` / `default_values` / `env`. |
| `Set` with `possible_values` | ✅ | Fuzzy single-select. |
| `Set` with `ValueHint::*Path` | ✅ | File walker rooted at `./`. See ValueHint table. |
| `Append` | 🟡 | Line editor in a loop; same gaps as `Set`. |
| `Count` | ✅ | Emits N copies of the flag. |
| `SetTrue` / `SetFalse` | ✅ | Emits the flag once. |
| `Help` / `HelpShort` / `HelpLong` / `Version` | ✅ | Filtered out (we never prompt for them). |

| `Arg` value-shaping API | Status | Notes |
|---|---|---|
| `get_possible_values()` | ✅ | Drives the enum picker. |
| `get_value_names()` | ❌ | Multi-value prompts (e.g. `--coords <X> <Y>`) collapse into one prompt. |
| `get_num_args()` | ❌ | We treat every value-bearing arg as `num_args(1)`; no support for `0..=1`, `1..`, fixed `N`. |
| `get_value_delimiter()` | ❌ | We never join values with the delimiter (`--items=a,b,c`). |
| `get_value_terminator()` | ❌ | Variadic positional with a stop-token isn't modelled. |
| `get_default_values()` | ❌ | Should pre-fill the line editor / default the picker cursor. |
| `get_env()` | ❌ | Should pre-fill from the env var when set. |
| `get_value_parser()` | ❌ | No type echo (e.g. "(integer)"); no client-side validation. |
| `is_ignore_case_set()` | 🟡 | Fuzzy matching is case-insensitive by default in fuzzy-tui (`CaseMode::Smart`), so this works in practice; we don't propagate the flag explicitly. |
| `is_allow_hyphen_values_set()` | ❌ | Free-form values that start with `-` may confuse downstream `parse_from`. |
| `is_require_equals_set()` | ❌ | We emit `--foo VAL` with a space; should emit `--foo=VAL` when this is set. |
| `is_trailing_var_arg_set()` | ❌ | The "everything after this is verbatim" mode isn't recognised. |
| `is_last_set()` | ❌ | Args after `--` aren't placed correctly; we'd need to insert `--` before them. |
| `is_global_set()` | ❌ | Globals propagated from a parent command aren't shown on subcommand pickers. |
| `is_exclusive_set()` | ❌ | Exclusive args aren't enforced in the multi-select. |

## ValueHint coverage

| `ValueHint` variant | Status | Notes |
|---|---|---|
| `Unknown` | ✅ | Falls through to free-form. |
| `Other` | ✅ | Same. |
| `AnyPath` | ✅ | Walker with files + dirs. |
| `FilePath` | ✅ | Walker with files only. |
| `DirPath` | ✅ | Walker with dirs only. |
| `ExecutablePath` | 🟡 | Currently same as `FilePath`; doesn't filter on the executable bit. |
| `CommandName` | ❌ | Should walk `$PATH` and present executables. |
| `CommandString` / `CommandWithArguments` | ❌ | Free-form prompt with no completion. |
| `Username` | ❌ | Could read `/etc/passwd` or `getent passwd`. |
| `Hostname` | ❌ | Could read `/etc/hosts` or `~/.ssh/known_hosts`. |
| `Url` | ❌ | Free-form. |
| `EmailAddress` | ❌ | Free-form. |

## Argument groups & constraints

| `ArgGroup` API | Status | Notes |
|---|---|---|
| `Command::get_groups()` | ❌ | We don't enumerate groups at all. |
| `ArgGroup::get_args()` / `is_required_set()` / `is_multiple()` | ❌ | A required-single group should present as a *single-select picker scoped to its members*, not a multi-select. |
| `ArgGroup::conflicts_with` / `conflicts_with_all` | ❌ | Marking conflicting args in the multi-select isn't blocked. |
| `ArgGroup::requires` / `requires_all` | ❌ | Marking arg A doesn't auto-include A's required dependencies. |
| `Command::get_arg_conflicts_with(arg)` | ❌ | Same — per-arg conflicts ignored. |

## Help & docs

| What | Status | Notes |
|---|---|---|
| Show `get_about` in subcommand picker | ✅ | |
| Show `get_help` in args multi-select | ✅ | |
| `--help` preview pane | ❌ | Could render `cmd.render_help()` (or `render_long_help()`) in fuzzy-tui's preview pane, scoped to the hovered subcommand/arg. |
| Cancel-back navigation | ❌ | Esc in the args picker aborts entirely; should bounce back to the subcommand picker. |
| Recap before dispatch | ❌ | Could echo the assembled argv and require Enter to confirm. |

## Edge cases & parser modes

| Mode | Status | Notes |
|---|---|---|
| `Command::no_binary_name(true)` | ❌ | We always prepend the program name; would break `parse_from` for those. |
| `Command::propagate_version(true)` | n/a | Display-only, no action needed. |
| Hidden help subcommand (`disable_help_subcommand`) | ❌ | We don't filter the auto-injected `help` subcommand. |
| Color / styling (`get_color()`, `get_styles()`) | ❌ | We always use fuzzy-tui's `Theme::DARK`; should respect the host CLI's preference. |
| Async / streaming arg lists | n/a | No use case for clap. |

## UX / polish (no clap dep)

| Item | Notes |
|---|---|
| Configurable trigger | Today the host adds an `Interactive` subcommand manually. Could ship a `clap_tui::wrap(Cli::command(), Cli::parse)` helper that handles `--interactive` / `-i` automatically. |
| Re-edit loop | After a failed `parse_from` (clap rejected the assembled argv), drop back into the picker rather than exit. |
| History | Persist the last-chosen subcommand / args per program in `~/.cache/clap-tui/<program>.history` for next-time defaults. |
| Walker root | `walker_for_hint` is hard-coded to `./`; should accept a `WalkerOpts`-derived root from caller config. |
| Theming | Pass through a `clap_tui::Theme` so callers can override fuzzy-tui's defaults. |
| `derive(Interactive)` proc-macro | Sugar over the runtime API; lets users add `#[interactive(walker = "files")]` hints that the runtime API can't read from clap. |
| Tests | Today we test pure helpers (`arg_flag_form`, `arg_label`, `walker_for_hint`). The picker-driving paths are untested because they need a TTY; explore `expectrl` or PTY mocking for integration. |

---

## Recommended order

1. **Hidden-arg / help-subcommand filtering** (`is_hide_set`, `disable_help_subcommand`) — small, removes obvious noise from pickers.
2. **`get_default_values` + `get_env` pre-fill** — high-value UX win for very little code.
3. **`ArgGroup` constraint enforcement** — the largest correctness gap; required-single groups in particular show up in real CLIs (e.g. `cargo build --release | --debug`).
4. **`get_value_names` + `get_num_args`** — needed for any arg with `num_args >= 2` (think `--bind HOST PORT`); today these silently break.
5. **`is_require_equals_set` and `is_allow_hyphen_values_set`** — small, fixes correctness for a niche of CLIs.
6. **`is_global_set` propagation** — surface global flags on every subcommand picker, not just the root.
7. **`render_help()` preview pane** — ergonomic boost; once `get_long_help` etc. are wired this drops out almost free.
8. **`CommandName` walker via `$PATH`** — useful for `sudo`/`env`-style wrappers.
9. **Cancel-back navigation + re-edit loop** — fixes the Esc-aborts-everything pain.
10. **`derive(Interactive)` proc-macro** — only after attribute hints become genuinely necessary; the runtime API should stay first-class.
