# click-tui — feature roadmap (planning doc, not yet implemented)

A Python equivalent of `clap-tui`: drop a fuzzy-finding TUI in front
of any [Click](https://click.palletsprojects.com/) CLI. Aims for
parity with `clap-tui`'s feature set, plus first-class support for
the things Click has and Clap doesn't (`prompt=True`, `hide_input`,
`chain=True` groups, `File` / `IntRange` / `Tuple` types, etc.).

## Status legend

- ✅ — fully covered.
- 🟡 — partially covered (basic support; misses a sub-case).
- ❌ — not covered.

All entries below are ❌ today — this is a planning doc.

---

## Goals

- Same UX as `clap-tui`: subcommand picker → multi-select args
  (locked-required, Tab to mark, Ctrl+S/R/T bulk shortcuts) →
  per-arg value prompts → confirm-then-dispatch.
- One-line integration on the host side:
  ```python
  import click_tui
  @click.command()
  ...
  def cli(...):
      ...
  if __name__ == "__main__":
      click_tui.run(cli)
  ```
- Reuse the matcher + render engine from `fuzzy-tui`'s lib via a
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
│    click_tui.run(cli)                                       │
├─────────────────────────────────────────────────────────────┤
│  click_tui (Python module — bundled in the wheel)           │
│    • Click introspection (Command, Group, Parameter, types) │
│    • Subcommand-walk + args picker orchestration            │
│    • Trigger detection, confirm step, value prompts         │
├─────────────────────────────────────────────────────────────┤
│  click_tui_native (PyO3 cdylib — `crates/click-tui-py/`)    │
│    • `Picker` class wrapping `fuzzy_tui::tui::run`          │
│    • Multi-select w/ locked marks                           │
│    • Preview pane via `PreviewProvider` closure             │
│    • File walker via `fuzzy_tui::input::walk_files`         │
├─────────────────────────────────────────────────────────────┤
│  fuzzy-tui (Rust library — already exists)                  │
└─────────────────────────────────────────────────────────────┘
```

**Crate layout:** `crates/click-tui-py/` mirrors `fuzzy-matcher-py`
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

| Click API | clap-tui equivalent | Plan |
|---|---|---|
| `Group.list_commands(ctx)` | `Command::get_subcommands` | Recursive single-select picker. Click sorts alphabetically by default; user-supplied `list_commands` override is honored. |
| `Command.get_help(ctx)` | `Command::render_help` | Pre-render per subcommand into a `dict[name, str]`; closure becomes a hashmap lookup in the preview pane. |
| `Command.short_help` | `Command::get_about` | Second column of the picker. |
| `Command.help` | `Command::get_long_about` | Optional preview-pane source if `short_help` is empty. |
| `Command.hidden` | `is_hide_set` | Filter from the picker. |
| `Command.deprecated` | n/a | Visible but with a `[deprecated]` tag in the third column. |
| `Group.invoke_without_command` | n/a (Clap-specific) | Add a sentinel row `<run group: …>` so the user can opt to run the group itself with no subcommand. |
| `Group.chain=True` | n/a (Clap-specific) | Multi-select on the subcommand picker. The selected subcommands run sequentially via Click's chain machinery. |
| `MultiCommand.subcommand_metavar` | `Command::subcommand_value_name` | Header text. |
| `CommandCollection` | n/a | Treat as a virtual Group; merge all member groups' subcommands. |
| Auto-injected `--help` / `--version` | filtered | Filter by name match (`help`, `version`) like clap-tui. |

## Argument multi-select picker (Parameter)

| Click API | clap-tui equivalent | Plan |
|---|---|---|
| `Command.get_params(ctx)` | `Command::get_arguments` | Drives the multi-select. |
| `Parameter.name` | `Arg::get_id` | Used for argv emission. |
| `Parameter.required` | `is_required_set` | `[req]` tag + locked-mark via fuzzy-tui's `locked_marks`. |
| `Parameter.hidden` (Option) | `is_hide_set` | Filter from picker. |
| `Parameter.help` (Option) | `Arg::get_help` | Third column. |
| `Parameter.metavar` | n/a directly | Use as the display name when set; falls back to `name.upper()`. |
| `Parameter.opts` / `secondary_opts` | `get_long` / `get_short` | First column = `--long` (or first opt); aliases folded into matchable text. |
| `Parameter.deprecated` | n/a | `[deprecated]` tag. |
| Argument vs Option | positional vs named | `Argument` → angle-bracket display `<NAME>`; `Option` → flag display `--name`. |

## Argument value prompts

### By action type

| Click feature | clap-tui equivalent | Plan |
|---|---|---|
| `Option(is_flag=True)` | `ArgAction::SetTrue` | Marked = emit the flag once, no value prompt. |
| `Option(count=True)` | `ArgAction::Count` | "How many?" prompt → emit N copies. |
| `Option(multiple=True)` | `ArgAction::Append` | Loop prompt; Esc stops, keeps collected. |
| `Option(prompt="Foo")` | n/a | Click already prompts. Two policy options (TBD): (a) skip these args entirely in the picker, let Click prompt as usual; (b) drive Click's prompt through our line editor for visual consistency. Recommend (a) for v1. |
| `Option(hide_input=True, prompt=...)` | n/a | Same as above + treat as masked input — needed for password fields. |
| `Option(confirmation_prompt=True, prompt=...)` | n/a | Re-prompt + compare. |

### By type

| Click `ParamType` | clap-tui equivalent | Plan |
|---|---|---|
| `STRING` (default) | free-form | Line editor. |
| `INT` / `FLOAT` / `BOOL` | free-form | Line editor; type echo in prompt (e.g. `port (integer): `). |
| `Choice(choices=…)` | `possible_values` | Fuzzy single-select. `case_sensitive` honored via matcher case mode. |
| `IntRange(min, max)` | n/a | Show range in prompt (e.g. `count (1..100): `); reject out-of-range with reprompt. Same for `FloatRange`. |
| `Path(file_okay=True, dir_okay=False)` | `ValueHint::FilePath` | Walker for files only. |
| `Path(file_okay=False, dir_okay=True)` | `ValueHint::DirPath` | Walker for dirs only. |
| `Path(file_okay=True, dir_okay=True)` | `ValueHint::AnyPath` | Walker for both. |
| `Path(executable=True)` | `ValueHint::ExecutablePath` | Walker filtered by mode `& 0o111`. |
| `Path(exists=True)` | n/a | Walker output is filtered to paths that exist (the walker only returns existing entries by construction; just don't add fictitious ones). |
| `File(mode=…)` | `ValueHint::FilePath` (then Click opens it) | Same as `Path(file_okay=True)` for picking; Click handles the actual `open()`. |
| `DateTime(formats=…)` | n/a | Show format hint in prompt; let Click validate. |
| `UUID` | n/a | Free-form with `(uuid)` hint. |
| `Tuple(…)` | n/a directly | Multi-value prompt; one slot per element of the tuple, each with its own type-specific prompt. |
| `FuncParamType` (custom) | `value_parser` | Free-form; let Click's converter validate, surface errors via re-edit loop. |

### Pre-fill hints

| Click | clap-tui | Plan |
|---|---|---|
| `Parameter.get_default(ctx)` | `get_default_values` | Show as `[default: X]` in the prompt. Empty input → don't emit; Click uses the default. |
| `Parameter.envvar` (str or list) | `get_env` | Resolve via `os.environ`; show as `[env $VAR=value]` (or `[env $VAR]` if unset). Multiple env vars → first set wins. |
| `Parameter.show_envvar` | n/a | Always show in our hint regardless of this flag. |
| `Parameter.show_choices` | n/a | We always offer the picker for `Choice`; this flag is help-rendering-only in Click. |

## Argument constraints

| Click feature | clap-tui equivalent | Plan |
|---|---|---|
| `nargs=1` (default) | single value | One prompt slot. |
| `nargs=N` (fixed) | `get_num_args` (max_values) | N prompt slots; metavar list per slot if `Tuple`. |
| `nargs=-1` (variadic) | `is_trailing_var_arg_set`-ish | Loop until empty (same as `multiple=True`). |
| `Click.Choice` case sensitivity | n/a | Pass through to the matcher's `CaseMode`. |
| Argument groups (Click 8 has `argument`-level constraints via callbacks, no first-class groups) | `ArgGroup` | Click doesn't have first-class arg groups. Skip — use callbacks for cross-arg validation, surfaced via re-edit loop. |
| `Option(envvar=...)` already mentioned above | | |

## Help & docs

| Item | Plan |
|---|---|
| Subcommand help preview pane | `cmd.get_help(ctx)` rendered into a dict, surfaced via `PreviewProvider`. Same approach as clap-tui. |
| Args picker help text | Per-arg `Option.help`; `get_help_record(ctx)` for the full display tuple. |
| `[required; default: X; env $V=Y; range: 1..100]` prefill hint | Composed from `required`, `get_default`, `envvar`, range bounds (for `IntRange`/`FloatRange`), `Tuple` element types. |
| `--help` / `--version` filtering | Filter Click's auto-injected help/version options (recognized by `Option.is_flag` + `name in ("help", "version")`). |
| Cancel-back navigation | Same as clap-tui: Esc pops one level (value → args picker → subcommand picker → cancel). |
| Recap before dispatch | Same shell-quoted preview + `y/N` prompt (default no). |

## Edge cases & parser modes

| Mode | Plan |
|---|---|
| `Group(chain=True)` | Multi-select on the subcommand picker; assemble a chain like `mycli sub1 sub2 sub3`. Each sub's args picker fires in order. |
| `Group(invoke_without_command=True)` | Sentinel row `<run group: …>` in the subcommand picker. |
| `Click.pass_context` / `pass_obj` | TUI-irrelevant — Click handles plumbing. |
| `confirmation_option` / `password_option` | Decorators expand to `Option(prompt=…, confirmation_prompt=True, hide_input=True)`. Handle through the policy chosen above. |
| `Context.color` / `Context.terminal_width` | Honor for help-pane rendering only. |
| `add_help_option=False` on a Command | No `help` to filter; nothing to do. |

## UX / polish

| Item | Plan |
|---|---|
| Configurable trigger | `click_tui.run(cli, config=Config(triggers=[...], env_var="MYAPP_TUI"))`. |
| Re-edit loop | After Click rejects the assembled argv, re-show the picker. |
| History | `~/.cache/click-tui/<program>.history` — same JSONL format clap-tui's roadmap proposes. |
| Walker root | `Config.walker_root`. |
| Theming | Pass-through via `Config.theme`. |
| Shell-quoting in preview | Smart-quote (bare when safe, single-quoted otherwise). Same logic as clap-tui's `shell_quote_smart`. |
| Tests | Unit-test the pure-Python pieces (introspection → picker entries, argv assembly). Drive the picker via PTY mocking — out of scope for v1 like clap-tui. |

---

## Click features clap-tui doesn't have (extra work specific to this crate)

These are the items that don't appear in clap-tui's roadmap because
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

1. **Crate skeleton + PyO3 picker bindings.** New `click-tui-py`
   crate (already scaffolded). Expose `Picker`, `PreviewSource`,
   `walk_files`, `shell_format` to Python via PyO3, wrapping
   `fuzzy_tui::tui::run`. Verify `import click_tui_native` works
   after `maturin develop`.

2. **Click introspection + subcommand picker.** Pure-Python module
   `click_tui` that takes a `click.BaseCommand`, walks its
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
   clap-tui's `arg_with_values` shape.

7. **Cancel-back navigation + re-edit loop.** Same path-stack
   structure as clap-tui's `run_inner` / `args_loop`. Failed Click
   parses re-enter the picker.

8. **Confirm-before-run.** Smart shell-quoted preview + `y/N`
   prompt. Same `shell_quote_smart` logic as clap-tui.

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
    clap-tui's roadmap), `derive`-equivalent (likely a decorator
    `@click_tui.augment` for per-param overrides — Click already
    has rich callbacks, so this may not be necessary).**

---

## Open questions

- **`prompt=True` policy** — skip-by-default vs drive-by-default.
  Recommend skip in v1. Revisit after dogfooding.
- **`chain=True` UX** — multi-select feels right, but how do we
  surface the assembled chain in the confirm preview? Probably
  `mycli sub1 --foo bar sub2 --baz qux`. Worth prototyping.
- **Auto-detection of "this is a Click app"** — should we ship a
  `click_tui` console-script entry point that takes a module path
  (`click_tui mymodule:cli`) and drives any Click app from outside?
  Useful for users who don't want to modify their CLI's source.
- **Per-parameter callbacks (`callback=…`)** — Click options can
  declare a callback that fires post-parse with the value. Our
  picker doesn't run those; Click does (after dispatch). No-op
  for the picker layer.
- **PyO3 0.22 vs newer** — `fuzzy-matcher-py` uses 0.22; pin
  the same version for consistency (or bump both to the latest in
  a separate change).

---

## Recommended scope for v1

Phases 1–8 (the parity-with-clap-tui set) plus phase 9's
`hide_input` + `IntRange` + `Tuple` (the Click features most
likely to bite users immediately). Defer history persistence and
the augment-decorator equivalent like clap-tui did.
