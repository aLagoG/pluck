# pluck-clap — feature roadmap vs clap's introspection surface

What `clap` v4 lets us inspect on a `Command` / `Arg` / `ArgGroup`,
and what pluck-clap currently does with each piece. Update this file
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
| `is_ignore_case_set()` | 🟡 | Fuzzy matching is case-insensitive by default in pluck-tui (`CaseMode::Smart`); we don't propagate the flag explicitly. |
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
| `ArgGroup::conflicts_with` / `conflicts_with_all` | 🟡 | Surfaced as a stderr warning after multi-select; not blocked at toggle time (would require a pluck-tui constraint hook). |
| `ArgGroup::requires` / `requires_all` | ❌ | Marking arg A doesn't auto-include A's required dependencies. (No public getter on `Arg`.) |
| `Command::get_arg_conflicts_with(arg)` | ✅ | Drives the conflict warning. |

## Help & docs

| What | Status | Notes |
|---|---|---|
| Show `get_about` in subcommand picker | ✅ | |
| Show `get_help` in args multi-select | ✅ | |
| `[required; default: X; env $V=Y]` prefill hint | ✅ | Appended to every value prompt. |
| `--help` preview pane | ✅ | Subcommand picker drives a pluck-tui `PreviewProvider` closure that calls `cmd.find_subcommand(name).render_help().to_string()`. Pane placement configurable via `Config::preview_window`. |
| Cancel-back navigation | ✅ | Esc pops one level: value prompt → re-show args picker; args picker → parent subcommand picker; subcommand picker (non-root) → grandparent; root → cancel. |
| Re-edit loop on parse failure | ✅ | `pluck_clap::run_with_retry(cmd, cfg, parser)` re-enters the picker when clap rejects the assembled argv. |
| Recap before dispatch | ✅ | After the picker assembles argv, `parse` shell-formats it (proper single-quoting), prints to stderr, and asks `run? [y/N]` — defaulting to no so an accidental Enter doesn't fire anything destructive. Disable via `Config::confirm_before_run = false`. |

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
| Configurable trigger | ✅ | `pluck_clap::parse::<Cli>()` is a one-line drop-in for `Cli::parse()` that auto-detects `interactive` / `--interactive` / `-i` argv tokens or the `CLAP_TUI` env var being set. Triggers are configurable via `Config::triggers` / `Config::env_var` and are filtered from the picker so selecting one wouldn't re-enter the picker. |
| Re-edit loop | ✅ | `run_with_retry` re-enters the picker on parse rejection. |
| History | ❌ | Persist last-chosen subcommand / args per program in `~/.cache/pluck-clap/<program>.history`. |
| Walker root | ✅ | `Config::walker_root` (also `walker_hidden`, `walker_follow`). |
| Theming | ✅ | `Config::theme` plumbed through to every picker. |
| `derive(Interactive)` proc-macro | ❌ | Sugar over the runtime API; future work in its own crate. |
| Tests | 🟡 | 17 unit tests + 4 doc-tests on pure helpers; picker-driving paths still untested (need PTY mocking). |

---

## Recommended next batch

What's left worth doing next, ranked by correctness-per-effort:

1. **`get_value_delimiter()`** — small, fixes `--items=a,b,c` style.
2. **`is_arg_required_else_help_set()`** — block accept on a leaf with zero args when this is set.
3. **`get_aliases()` (hidden too)** — fold even hidden aliases into the matchable text so power-user shortcuts still work.
4. **History persistence** — see detailed plan below.
5. **`derive(Interactive)` proc-macro** — see detailed plan below.

The runtime API is now feature-complete for ~90 % of real-world clap CLIs.

## Internal hardening — deferred from the deep-review pass

- **`wants_interactive` argv collision** (`src/lib.rs`). The current
  predicate scans every argv token for literal `--interactive` or
  `-i` with no awareness of `--`, `=`, or that the previous token
  might consume a value. So `mycli --tag --interactive` (where
  `--tag` takes a value) wrongly enters interactive mode, and
  `mycli ls -- -i` (positional file named `-i`) does too. Fix:
  stop scanning at the first `--`, and either delegate to a real
  clap parse pass or accept only when the flag appears as the
  first non-program token. Worth doing once a downstream CLI hits it
  in real life — until then, document that the host CLI must not
  define an arg named `interactive` / `i`.

---

## Detailed plan: history persistence

**Status:** ❌ not implemented. Effort: **M** (~200 lines, half day, plus a privacy-policy decision).

### Goal

Persist accepted invocations per program so a power user can hit Enter on a `<recent>` row in the subcommand picker to replay last time's pick — and so an "undo to recent state" workflow becomes trivial.

### Storage

- Path: `${XDG_CACHE_HOME:-$HOME/.cache}/pluck-clap/<program>.history`. Use `program = cmd.get_name()` (sanitised — replace `/` with `-`).
- Format: append-only JSONL, one line per accepted invocation. First line is a schema marker so we can ignore unknown formats forever:

  ```jsonl
  {"v": 1}
  {"ts": 1735000000, "argv": ["myapp", "build", "--release"]}
  {"ts": 1735000123, "argv": ["myapp", "test", "--filter", "io"]}
  ```

- Cap at ~200 entries. When the file grows past ~250 lines, rewrite truncated to the last 200.
- Concurrent writes: rely on `O_APPEND` atomicity for sub-PIPE_BUF writes (POSIX guarantee). Each entry is a single `write(2)` call. Skip Windows for v1.

### UI integration

- On entering `run_inner`, read the history (best-effort: any IO error → empty list).
- Dedupe by argv (latest occurrence wins), keep the last 5 unique entries.
- Prepend them to the *root* subcommand picker as rows: `<recent: build --release>\trecent invocation`.
- When the user picks a `<recent: …>` row, parse the argv-tail back, skip the rest of the picker flow, and return the argv directly.
- After `run_with_retry` succeeds, append the accepted argv to the history file.

### Privacy policy

- **Default off.** Argvs may contain secrets (`--token`, `--password`, `--api-key`, `--ssh-key`).
- New `Config::history_enabled: bool` (default `false`). When `false`, both read and write are no-ops.
- When enabled, also support a `Config::history_skip_args: Vec<String>` denylist (default: `["token", "password", "secret", "key", "auth", "credential"]`). If any chosen arg's id contains a denylist substring (case-insensitive), the entry is *not* persisted; we surface a one-line stderr note explaining why.
- Document the file path + privacy posture in the crate-level rustdoc and in `pluck-clap-demo --help`.

### Files

- New: `crates/pluck-clap/src/history.rs` (~150 lines). Public surface: `read(program)` → `Vec<HistoryEntry>`, `append(program, argv)`, `prune(program, max)`. Uses `std::fs` + a hand-rolled JSON serialiser (avoids pulling `serde_json` for a 2-field record).
- `crates/pluck-clap/src/lib.rs`: ~50 lines to integrate (read at picker-start, prepend rows, intercept `<recent>` selections, append after `run_with_retry`).
- `crates/pluck-clap/src/main.rs` (demo): toggle `history_enabled = true` so the demo shows the feature.
- ROADMAP.md: flip the row to ✅ + update %.

### Test plan

- Unit tests in `history.rs` for the serialiser/deserialiser round-trip, the prune-to-200 logic, and the denylist filtering. All using a `tempfile`-style scratch path so we don't touch the real XDG cache.
- No integration test for the picker-prepended rows (needs PTY).

### Risks / open questions

- **Schema versioning.** The `{"v": 1}` header lets us drop unknown formats; bumping to v2 would mean writing a new file + ignoring the old. Acceptable.
- **Cross-host argv portability.** A `cargo build --target=x86_64-...` recorded on Linux would replay on macOS as a path that doesn't exist. We replay verbatim and let clap reject if invalid; user gets re-edit loop via `run_with_retry`.
- **Denylist coverage.** Substring match is dumb but fast; users with custom secret-flag names need to extend `history_skip_args`. Document this.

---

## Detailed plan: `derive(Interactive)` proc-macro

**Status:** ❌ not implemented. Effort: **L** (~500 lines, 1–2 days, plus ongoing maintenance).

### Goal

Let users opt into per-arg overrides that the runtime API can't see (because clap doesn't carry custom attributes), via a derive macro that reads `#[interactive(...)]` attributes:

```rust
#[derive(Parser, Interactive)]
struct Cli {
    /// Picker walks /etc instead of the default `./`.
    #[interactive(walker_root = "/etc")]
    config: PathBuf,

    /// Custom value source — picker calls this function to populate
    /// the list. Signature: `fn() -> Vec<String>`.
    #[interactive(value_source = git_branches)]
    branch: String,

    /// Skip this arg in the picker entirely (still parsed normally
    /// from the command line).
    #[interactive(skip)]
    debug_only: bool,

    #[command(subcommand)]
    cmd: Cmd,
}

fn main() {
    let cli = Cli::interactive_or_parse();
}

fn git_branches() -> Vec<String> {
    /* `git branch --format='%(refname:short)' | …` */
}
```

### Required runtime API change

`Config` is currently global (one walker root for all args). The macro needs *per-arg* overrides, so the runtime API must grow:

```rust
pub struct Config {
    // …existing globals…
    pub per_arg: std::collections::HashMap<String, ArgConfig>,
}

#[derive(Default)]
pub struct ArgConfig {
    /// Override `Config::walker_root` for this arg.
    pub walker_root: Option<PathBuf>,
    /// Replace the picker's value source entirely.
    pub value_source: Option<Box<dyn Fn() -> Vec<String> + Send + Sync>>,
    /// Skip this arg from the multi-select.
    pub skip: bool,
}
```

`prompt_for_arg` and `walker_for_hint` consult `per_arg.get(arg.get_id().as_str())` before falling back to globals. Mostly a 30-line addition.

### Macro crate

- New crate: `crates/pluck-clap-derive/`.
  - `Cargo.toml`: `[lib] proc-macro = true`, deps on `syn = "2"`, `quote = "1"`, `proc-macro2 = "1"`.
  - `src/lib.rs`: defines `#[proc_macro_derive(Interactive, attributes(interactive))]`. Walks the input `DeriveInput`, finds named fields, parses each field's `#[interactive(...)]` attribute, generates an `interactive_or_parse` impl that:
    1. Builds a `pluck_clap::Config` populated with `per_arg` entries derived from the attributes.
    2. If `wants_interactive(env::args())`, calls `pluck_clap::run_with_retry(Self::command(), config, Self::try_parse_from)`.
    3. Else calls `Self::parse()`.
- Re-exported from `pluck-clap` behind a `derive` feature so users who don't want the proc-macro overhead don't pay for it.

### Attribute grammar

```text
#[interactive(walker_root = "PATH")]                   // string literal
#[interactive(walker_hidden, walker_follow)]           // bool toggles
#[interactive(value_source = path::to::function)]      // path expr
#[interactive(skip)]                                    // bool toggle
```

`value_source = path::to::function` is preferred over `value_source = "name"` (registry lookup): the macro can emit `path::to::function` directly, no runtime registry needed, type-checked by the compiler.

### Files

- New crate: `crates/pluck-clap-derive/{Cargo.toml, src/lib.rs}` — ~300 lines (most of it `syn` walking + `quote!` codegen).
- `crates/pluck-clap/Cargo.toml`: add `[features] derive = ["dep:pluck-clap-derive"]` and an `[dependencies] pluck-clap-derive = { path = "../pluck-clap-derive", optional = true }`.
- `crates/pluck-clap/src/lib.rs`: ~100 lines for the `ArgConfig` plumbing and a `pub use pluck_clap_derive::Interactive` behind `cfg(feature = "derive")`.
- `crates/pluck-clap/src/main.rs` (demo): one new subcommand showing a `value_source = …` field so the derive path is exercised.
- Workspace `Cargo.toml`: add the new crate.
- New trybuild-style smoke tests under `crates/pluck-clap-derive/tests/` for the macro expansion (compile-fail tests for malformed attributes, compile-pass tests for the happy path).

### Test plan

- `trybuild` for the macro expansion (compile-pass + compile-fail).
- Unit tests in `pluck-clap` for `ArgConfig` precedence (per-arg overrides global; missing per-arg falls through).
- Demo CLI used as the integration test surface.

### Risks / open questions

- **Compile-time cost.** Proc-macros add ~3–5s to the consuming crate's clean build. Gating behind a feature is essential.
- **Maintenance burden.** Tracks `clap_derive`'s evolution loosely (we don't parse clap attributes, only our own). Risk is small as long as we stay attribute-isolated.
- **`syn::Path` vs `syn::ExprPath`.** For `value_source = path::to::fn`, the parser needs to accept either. Decide before implementation.
- **Field id ↔ clap arg id matching.** The macro sees the Rust field name; clap uses `Arg::new("name")` (defaults to the field name in `derive(Parser)`). For `#[arg(id = "...")]` overrides, the macro must read clap's own attribute and map accordingly. Adds ~50 lines of attribute walking.
- **Generic parents.** `Cli<T>` would complicate the macro; restrict to non-generic top-level structs in v1.
- **Blast radius.** The macro changes touch every consumer who opts into `derive`. Bundle with a major version bump.

### Recommended sequencing

1. Land the `ArgConfig` runtime extension first, with public docs but no derive macro. Verify it works by hand-constructing a `Config` in the demo.
2. Add the derive crate as a separate commit, gated behind `derive`.
3. Write trybuild tests covering the attribute grammar.
4. Document in the demo's README + a top-level `examples/` entry.
