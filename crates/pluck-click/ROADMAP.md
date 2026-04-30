# pluck-click — feature roadmap (planning doc, not yet implemented)

A Python equivalent of `pluck-clap`: drop a fuzzy-finding TUI in front
of any [Click](https://click.palletsprojects.com/) CLI. Aims for
parity with `pluck-clap`'s feature set, plus first-class support for
the things Click has and Clap doesn't (`prompt=True`, `hide_input`,
`chain=True` groups, `File` / `IntRange` / `Tuple` types, etc.).

## Status legend

- ✅ — fully covered.
- 🟡 — partially covered (basic support; misses a sub-case).
- ❌ — not covered.

v1 shipped — phases 1–10 plus most of phase 9. The status legend
below reflects what's actually wired up; phase 11 (history,
augment-decorator) is still ❌.

---

## Goals

- Same UX as `pluck-clap`: subcommand picker → multi-select args
  (locked-required, Tab to mark, Ctrl+S/R/T bulk shortcuts) →
  per-arg value prompts → confirm-then-dispatch.
- One-line integration on the host side:
  ```python
  import pluck_click
  @click.command()
  ...
  def cli(...):
      ...
  if __name__ == "__main__":
      pluck_click.run(cli)
  ```
- Reuse the matcher + render engine from `pluck-tui`'s lib via a
  PyO3 layer — no reimplementing the picker in Python.

## Non-goals

- Replace `prompt_toolkit`-based pickers (e.g. InquirerPy). We're
  specifically a fuzzy/fzf-style picker for Click CLIs.
- Cover Click ≤ 7 idioms. Target Click 8.x.
- Cover argparse / typer / docopt — separate future crates if useful.

---

## Architecture

```
┌─────────────────────────────────────────────────────────────┐
│  Python user code                                           │
│    @click.command() … def cli(): …                          │
│    pluck_click.run(cli)                                       │
├─────────────────────────────────────────────────────────────┤
│  pluck_click (Python module — bundled in the wheel)           │
│    • Click introspection (Command, Group, Parameter, types) │
│    • Subcommand-walk + args picker orchestration            │
│    • Trigger detection, confirm step, value prompts         │
├─────────────────────────────────────────────────────────────┤
│  pluck_click_native (PyO3 cdylib — `crates/pluck-click/`)    │
│    • `Picker` class wrapping `pluck_tui::tui::run`          │
│    • Multi-select w/ locked marks                           │
│    • Preview pane via `PreviewProvider` closure             │
│    • File walker via `pluck_tui::input::walk_files`         │
├─────────────────────────────────────────────────────────────┤
│  pluck-tui (Rust library — already exists)                  │
└─────────────────────────────────────────────────────────────┘
```

**Crate layout:** `crates/pluck-click/` mirrors `pluck-py`
— Cargo.toml + pyproject.toml + maturin build.

**Public Rust → Python API surface (sketch):**
```python
class Picker:
    def __init__(self, items, *, multi=False, locked=None, theme="dark", ...): ...
    def run(self) -> list[str]: ...

class PreviewSource:
    def __init__(self, provider: Callable[[str], str]): ...

def walk_files(root: str, *, files: bool, dirs: bool, hidden: bool) -> list[str]: ...
def shell_format(argv: list[str]) -> str: ...
```

**Python module API:**
```python
def run(cli: click.BaseCommand, *, config: Config | None = None) -> Any: ...
def parse_or_run(cli: click.BaseCommand) -> None: ...

class Config:
    triggers: list[str] = ["interactive", "--interactive", "-i"]
    env_var: str | None = "CLICK_TUI"
    confirm_before_run: bool = True
    walker_root: str = "."
    walker_hidden: bool = False
    theme: str = "dark"
```

---

## Subcommand selection (Group / MultiCommand / CommandCollection)

| Click API | pluck-clap equivalent | Status |
|---|---|---|
| `Group.list_commands(ctx)` | `Command::get_subcommands` | ✅ Recursive single-select picker. |
| `Command.get_help(ctx)` | `Command::render_help` | ✅ Pre-rendered into a `dict[name, str]`; preview pane lookup. |
| `Command.short_help` | `Command::get_about` | ✅ Second column via `get_short_help_str`. |
| `Command.help` | `Command::get_long_about` | ✅ Falls into the preview pane (full help). |
| `Command.hidden` | `is_hide_set` | ✅ Filtered. |
| `Command.deprecated` | n/a | 🟡 Tag added on params; subcommand-level tag pending. |
| `Group.invoke_without_command` | n/a (Clap-specific) | ❌ — sentinel row for "run group itself" not yet added. |
| `Group.chain=True` | n/a (Clap-specific) | ❌ — multi-select on subcommand picker not yet added. |
| `MultiCommand.subcommand_metavar` | `Command::subcommand_value_name` | ❌ |
| `CommandCollection` | n/a | 🟡 Inherits from `MultiCommand` so the existing path works; not explicitly tested. |
| Auto-injected `--help` / `--version` | filtered | ✅ Filtered by name. |

## Argument multi-select picker (Parameter)

| Click API | pluck-clap equivalent | Status |
|---|---|---|
| `Command.get_params(ctx)` | `Command::get_arguments` | ✅ Drives the multi-select. |
| `Parameter.name` | `Arg::get_id` | ✅ Used for argv emission. |
| `Parameter.required` | `is_required_set` | ✅ `[req]` tag + locked-mark (◆). |
| `Parameter.hidden` (Option) | `is_hide_set` | ✅ Filtered. |
| `Parameter.help` (Option) | `Arg::get_help` | ✅ Third column. |
| `Parameter.metavar` | n/a directly | ✅ Used for `<METAVAR>` display on Arguments. |
| `Parameter.opts` / `secondary_opts` | `get_long` / `get_short` | ✅ Aliases folded into matchable text. |
| `Parameter.deprecated` | n/a | ✅ `[deprecated]` tag in the type column. |
| Argument vs Option | positional vs named | ✅ `<METAVAR>` for arguments, `--name` for options. |

## Argument value prompts

### By action type

| Click feature | pluck-clap equivalent | Status |
|---|---|---|
| `Option(is_flag=True)` | `ArgAction::SetTrue` | ✅ Marked = emit flag once, no prompt. |
| `Option(count=True)` | `ArgAction::Count` | ✅ "How many?" prompt → emit N copies. |
| `Option(multiple=True)` | `ArgAction::Append` | ✅ Loop prompt; Esc stops, keeps collected. |
| `Option(prompt="Foo")` | n/a | 🟡 v1 policy: skip in picker, Click prompts at parse. |
| `Option(hide_input=True, prompt=...)` | n/a | ❌ — masked input not yet wired. |
| `Option(confirmation_prompt=True, prompt=...)` | n/a | ❌ — falls through to Click. |

### By type

| Click `ParamType` | pluck-clap equivalent | Status |
|---|---|---|
| `STRING` (default) | free-form | ✅ Line editor. |
| `INT` / `FLOAT` / `BOOL` | free-form | 🟡 Line editor; type echo in label not yet added. |
| `Choice(choices=…)` | `possible_values` | ✅ Fuzzy single-select. |
| `IntRange(min, max)` | n/a | ✅ Range in `[range: a..b]` hint + client-side validation. |
| `Path(file_okay=True, dir_okay=False)` | `ValueHint::FilePath` | ✅ Walker for files. |
| `Path(file_okay=False, dir_okay=True)` | `ValueHint::DirPath` | ✅ Walker for dirs. |
| `Path(file_okay=True, dir_okay=True)` | `ValueHint::AnyPath` | ✅ Walker for both. |
| `Path(executable=True)` | `ValueHint::ExecutablePath` | ✅ Filtered by `mode & 0o111`. |
| `Path(exists=True)` | n/a | ✅ Walker only returns existing entries by construction. |
| `File(mode=…)` | `ValueHint::FilePath` (then Click opens it) | ✅ Walker for files; Click does the open. |
| `DateTime(formats=…)` | n/a | ❌ — format hint in label not yet shown. |
| `UUID` | n/a | 🟡 Falls through to free-form (no `(uuid)` hint yet). |
| `Tuple(…)` | n/a directly | ✅ Per-slot prompts; slot names from `Tuple.types`. |
| `FuncParamType` (custom) | `value_parser` | 🟡 Free-form; client-side validation only for ranges. Click's converter catches the rest at parse. |

### Pre-fill hints

| Click | pluck-clap | Status |
|---|---|---|
| `Parameter.get_default(ctx)` | `get_default_values` | ✅ `[default: X]` in label. Empty input → skip; Click applies default. |
| `Parameter.envvar` (str or list) | `get_env` | ✅ `[env $VAR=value]` (resolved) or `[env $VAR]` (unset). |
| `Parameter.show_envvar` | n/a | ✅ Always shown regardless. |
| `Parameter.show_choices` | n/a | ✅ Always opens picker for `Choice`. |

## Argument constraints

| Click feature | pluck-clap equivalent | Status |
|---|---|---|
| `nargs=1` (default) | single value | ✅ One prompt slot. |
| `nargs=N` (fixed) | `get_num_args` (max_values) | ✅ N prompt slots; `Tuple.types` names each slot. |
| `nargs=-1` (variadic) | `is_trailing_var_arg_set`-ish | ✅ Loop until empty (same as `multiple=True`). |
| `Click.Choice` case sensitivity | n/a | 🟡 Inherits matcher's `CaseMode::Smart`; the flag isn't propagated explicitly. |
| Argument groups | `ArgGroup` | ❌ Click has no first-class arg groups. |

## Help & docs

| Item | Status |
|---|---|
| Subcommand help preview pane | ✅ `cmd.get_help(ctx)` pre-rendered into a dict; preview lookup. |
| Args picker help text | ✅ Per-arg `help` in third column. |
| Pre-fill hint suffix | ✅ Composed from required + default + envvar + range bounds. |
| `--help` / `--version` filtering | ✅ Filtered by name. |
| Cancel-back navigation | ✅ Esc pops one level (value → args picker → subcommand picker → cancel). |
| Recap before dispatch | ✅ Smart shell-quoted preview + `y/N` defaulting to no. |

## Edge cases & parser modes

| Mode | Status |
|---|---|
| `Group(chain=True)` | ❌ — single-select on subcommand picker for now. |
| `Group(invoke_without_command=True)` | ❌ — no sentinel row yet. |
| `Click.pass_context` / `pass_obj` | ✅ Click handles after dispatch; nothing for us to do. |
| `confirmation_option` / `password_option` | ❌ — falls through to Click. |
| `Context.color` / `Context.terminal_width` | n/a — we use pluck-tui's render path with the configured `theme`. |
| `add_help_option=False` on a Command | ✅ No `help` to filter. |

## UX / polish

| Item | Status |
|---|---|
| Configurable trigger | ✅ `Config.triggers` + `Config.env_var` (default `"CLICK_TUI"`). |
| Re-edit loop | 🟡 Args-picker re-entry on value-prompt cancel works; Click parse failure → process exits (no full re-edit yet). |
| History | ❌ — same as pluck-clap. |
| Walker root | ✅ `Config.walker_root`. |
| Theming | ✅ `Config.theme` (`"dark"` / `"light"` / `"no-color"`). |
| Shell-quoting in preview | ✅ Smart-quote via `_native.shell_format`. |
| Tests | 🟡 Native module verified via end-to-end smoke; no pytest harness yet. |

---

## Click features pluck-clap doesn't have (extra work specific to this crate)

These are the items that don't appear in pluck-clap's roadmap because
they're Click-specific.

### `prompt=True` integration

Click options can declare `prompt="Foo"` to ask the user for a value
when omitted from argv. Our picker would normally drive every value
prompt itself, but Click users may have wired up the `prompt=`
mechanism for callback-side validation. **Policy for v1:** skip
those args in the picker entirely; if missing on dispatch, Click's
own prompt fires. Document the choice; add a `Config.respect_prompt`
toggle so power users can opt back in to driving the prompt
ourselves.

### `hide_input=True` (password input)

When set, the prompt should mask typed characters. Add a
`read_password()` helper to the Rust side (mirrors `read_line` but
echoes `*` per char) and route Click options with `hide_input=True`
through it.

### `confirmation_prompt=True`

Click re-prompts and compares. Easy to mirror: prompt twice, fail
if mismatch, re-enter on mismatch.

### `chain=True` groups

Click's `Group(chain=True)` lets the user run multiple subcommands
in sequence: `mycli sub1 sub2 sub3` invokes all three with shared
context. The subcommand picker should switch from single-select to
multi-select for `chain=True` groups; the assembled argv carries
each picked subcommand in order. Each subcommand then gets its own
args picker pass.

### `invoke_without_command=True`

The group itself is runnable. Add a sentinel row `<run group: NAME>`
at the top of the subcommand picker so the user can opt out of
descending. (clap doesn't expose anything analogous; this is a
Click-specific hook.)

### `File` type (vs `Path`)

`File` opens the file for the user (returns a file object).
`Path` returns a string. From the picker's POV they're the same:
present a file walker. Click's downstream `open()` handles the
read/write side once parse completes.

### `IntRange` / `FloatRange`

Show the range bounds in the prompt label (e.g. `port (1..65535):`).
Validate client-side — a value outside the range produces a
re-prompt instead of waiting for Click to reject.

### `DateTime`

Show the format string(s) as a hint. No client-side validation
(let Click do it).

### `Tuple` (composite types)

`Option(type=(int, str))` gives `nargs=2` with mixed types per slot.
Drive separate prompts per slot, each using the slot's individual
type (number prompt, line editor, etc.).

### `metavar` on parameters

Click's `metavar` is a custom display name for the param. Use it as
the display name when set, fall back to `name.upper()`.

### `Click.echo` / `Click.style` for output

TUI-irrelevant; we don't intercept Click's stdout/stderr.

### `Group.result_callback`

Click runs this after the subcommand returns. We don't need to do
anything — it fires after Click parses, after we've handed off.

### `Click.deprecated`

Both commands and parameters can be marked `deprecated`. Show a
`[deprecated]` tag in the picker so users get a heads-up before
selecting.

### `Click.UUID` / `Click.DateTime` types

Free-form prompts with type hints in the label. Click's converter
catches malformed input → re-edit loop fixes it.

---

## Implementation phases

Recommended sequence — each phase is a runnable, testable milestone.

1. **Crate skeleton + PyO3 picker bindings.** New `pluck-click`
   crate (already scaffolded). Expose `Picker`, `PreviewSource`,
   `walk_files`, `shell_format` to Python via PyO3, wrapping
   `pluck_tui::tui::run`. Verify `import pluck_click_native` works
   after `maturin develop`.

2. **Click introspection + subcommand picker.** Pure-Python module
   `pluck_click` that takes a `click.BaseCommand`, walks its
   `Group.list_commands` recursively, drives the `Picker` from (1)
   for selection, returns the selected leaf command + the path.

3. **Args multi-select with locked-required.** Build picker entries
   from `Command.get_params(ctx)`; filter hidden + auto-injected
   help/version; align columns; emit pre-marked locked entries for
   required params.

4. **Value prompts — basic types.** `STRING`, `INT`, `FLOAT`,
   `BOOL`, `Choice` (fuzzy single-select). Pre-fill hints
   (default + envvar) in the prompt label.

5. **Path / File types via the file walker.** Map `Path` flags to
   `WalkerOpts`; pop the walker for path-typed params.

6. **Multi-value, count, append, flag actions.** `multiple=True`,
   `count=True`, `is_flag=True`, `nargs=N`, `nargs=-1`. Mirrors
   pluck-clap's `arg_with_values` shape.

7. **Cancel-back navigation + re-edit loop.** Same path-stack
   structure as pluck-clap's `run_inner` / `args_loop`. Failed Click
   parses re-enter the picker.

8. **Confirm-before-run.** Smart shell-quoted preview + `y/N`
   prompt. Same `shell_quote_smart` logic as pluck-clap.

9. **Click-specific extras.**
   - `chain=True` groups → multi-select subcommand picker.
   - `invoke_without_command=True` → sentinel row.
   - `hide_input=True` → masked input (new `read_password` Rust helper).
   - `IntRange`/`FloatRange` → client-side range validation.
   - `Tuple` types → per-slot prompts.
   - `DateTime` types → format-hinted prompts.
   - `metavar` → display name override.
   - `deprecated` → `[deprecated]` tag.

10. **Trigger detection + `Config`.** Argv tokens
    (`interactive` / `--interactive` / `-i`) and `CLICK_TUI` env
    var. Strip triggers from argv before handing to Click.

11. **Polish: theming, walker root, history (deferred from
    pluck-clap's roadmap), `derive`-equivalent (likely a decorator
    `@pluck_click.augment` for per-param overrides — Click already
    has rich callbacks, so this may not be necessary).**

---

## Open questions

- **`prompt=True` policy** — skip-by-default vs drive-by-default.
  Recommend skip in v1. Revisit after dogfooding.
- **`chain=True` UX** — multi-select feels right, but how do we
  surface the assembled chain in the confirm preview? Probably
  `mycli sub1 --foo bar sub2 --baz qux`. Worth prototyping.
- **Auto-detection of "this is a Click app"** — should we ship a
  `pluck_click` console-script entry point that takes a module path
  (`pluck_click mymodule:cli`) and drives any Click app from outside?
  Useful for users who don't want to modify their CLI's source.
- **Per-parameter callbacks (`callback=…`)** — Click options can
  declare a callback that fires post-parse with the value. Our
  picker doesn't run those; Click does (after dispatch). No-op
  for the picker layer.
- **PyO3 0.22 vs newer** — `pluck-py` uses 0.22; pin
  the same version for consistency (or bump both to the latest in
  a separate change).

---

## Recommended scope for v1

Phases 1–8 (the parity-with-pluck-clap set) plus phase 9's
`hide_input` + `IntRange` + `Tuple` (the Click features most
likely to bite users immediately). Defer history persistence and
the augment-decorator equivalent like pluck-clap did.
