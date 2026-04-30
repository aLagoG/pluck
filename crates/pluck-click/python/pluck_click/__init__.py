"""pluck-click — drop a fuzzy-finding TUI in front of any Click CLI.

Public surface:

* :func:`run(cli)` — drop-in replacement for ``cli()`` (or
  ``cli.main()``); detects trigger tokens / env var, drives the
  picker, dispatches the assembled argv through Click.
* :class:`Config` — knobs (triggers, env var, walker root, theme,
  confirm-before-run).
* :class:`Cancelled` — raised when the user backs out of every level.

Typical use::

    import click
    import click_tui

    @click.command()
    @click.option("--name", required=True)
    def hello(name):
        click.echo(f"Hello, {name}")

    if __name__ == "__main__":
        click_tui.run(hello)

Triggers (configurable via ``Config``):

* ``mycli interactive``
* ``mycli --interactive``
* ``mycli -i``
* ``CLICK_TUI=1 mycli``

Without a trigger, falls through to ``cli.main()`` unchanged.
"""

from __future__ import annotations

import dataclasses
import os
import sys
from typing import Any, Callable, Sequence

import click

from . import click_tui_native as _native


# ---------------------------------------------------------------------------
# Public types
# ---------------------------------------------------------------------------


@dataclasses.dataclass
class Config:
    """Knobs for :func:`run`. Construct via ``Config()`` and override
    fields as needed; all fields have sensible defaults that match
    pluck-clap's behaviour."""

    #: Tokens that, if present anywhere in argv, drop into the picker.
    #: Subcommands and options matching these names (with or without
    #: leading dashes) are also hidden from the picker.
    triggers: list[str] = dataclasses.field(
        default_factory=lambda: ["interactive", "--interactive", "-i"]
    )
    #: Environment variable that, if set to any non-empty value, also
    #: drops into the picker. ``None`` disables the env check.
    env_var: str | None = "CLICK_TUI"
    #: Show the assembled argv and prompt y/N before dispatching.
    #: Defaults on so accidental Enter doesn't run anything destructive.
    confirm_before_run: bool = True
    #: File-walker root for ``Path``/``File``-typed parameters.
    walker_root: str = "."
    #: Include dotfiles/dotdirs in the file walker.
    walker_hidden: bool = False
    #: Visual theme — ``"dark"``, ``"light"``, or ``"no-color"``.
    theme: str = "dark"


class Cancelled(Exception):
    """Raised internally when the user backs out of every picker
    level. :func:`run` catches this and exits with status 130."""


# ---------------------------------------------------------------------------
# Public entry points
# ---------------------------------------------------------------------------


def run(cli: click.BaseCommand, config: Config | None = None) -> None:
    """Drive ``cli`` through the picker if a trigger is present;
    otherwise fall through to ``cli.main()``. Either way the call
    exits the process (via ``sys.exit``) — same shape as Click's
    ``cli()`` invocation pattern."""
    cfg = config or Config()
    argv = sys.argv[:]

    if not _wants_interactive(argv, cfg):
        cleaned = _strip_triggers(argv, cfg.triggers)
        cli.main(args=cleaned[1:], prog_name=cleaned[0])
        return

    try:
        assembled = _drive_picker(cli, cfg)
    except Cancelled:
        sys.stderr.write("pluck-click: cancelled\n")
        sys.exit(130)

    if cfg.confirm_before_run:
        _confirm_or_exit(assembled)
    cli.main(args=assembled[1:], prog_name=assembled[0])


# ---------------------------------------------------------------------------
# Trigger detection
# ---------------------------------------------------------------------------


def _wants_interactive(argv: Sequence[str], cfg: Config) -> bool:
    if cfg.env_var:
        v = os.environ.get(cfg.env_var, "")
        if v:
            return True
    triggers = set(cfg.triggers)
    return any(a in triggers for a in argv)


def _strip_triggers(argv: list[str], triggers: list[str]) -> list[str]:
    s = set(triggers)
    return [a for a in argv if a not in s]


# ---------------------------------------------------------------------------
# Subcommand walker + args picker orchestration
# ---------------------------------------------------------------------------


def _drive_picker(cli: click.BaseCommand, cfg: Config) -> list[str]:
    """Walk the subcommand tree, then run the args picker on the leaf,
    then collect values. Returns the assembled argv (program name first)."""
    program = sys.argv[0]
    argv: list[str] = [program]

    # Path-based traversal — each Esc pops one level. Matches the
    # cancel-back semantics of pluck-clap's `run_inner`.
    path: list[click.BaseCommand] = [cli]
    while True:
        current = path[-1]
        subs = _visible_subcommands(current, cfg)
        if not subs:
            # Leaf — drive args picker + value prompts, with re-entry
            # on value-prompt cancel.
            try:
                rest = _args_loop(current, cfg)
            except Cancelled:
                path.pop()
                if len(argv) > 1:
                    argv.pop()
                if not path:
                    raise
                continue
            argv.extend(rest)
            return argv

        try:
            picked = _pick_subcommand(current, subs, cfg)
        except Cancelled:
            if len(path) == 1:
                raise
            path.pop()
            argv.pop()
            continue

        argv.append(picked)
        ctx = click.Context(current)
        next_cmd = current.get_command(ctx, picked)  # type: ignore[union-attr]
        if next_cmd is None:
            # Shouldn't happen — picker only emits names from list_commands.
            raise Cancelled
        path.append(next_cmd)


def _visible_subcommands(
    cmd: click.BaseCommand, cfg: Config
) -> list[tuple[str, click.Command]]:
    """Return ``[(name, sub)]`` for every visible subcommand. Filters
    hidden ones, the auto-injected ``help`` subcommand, and any name
    matching a configured trigger."""
    if not isinstance(cmd, click.MultiCommand):
        return []
    ctx = click.Context(cmd)
    triggers_bare = {t for t in cfg.triggers if not t.startswith("-")}
    out: list[tuple[str, click.Command]] = []
    for name in cmd.list_commands(ctx):
        if name == "help" or name in triggers_bare:
            continue
        sub = cmd.get_command(ctx, name)
        if sub is None or sub.hidden:
            continue
        out.append((name, sub))
    return out


def _pick_subcommand(
    parent: click.BaseCommand,
    subs: list[tuple[str, click.Command]],
    cfg: Config,
) -> str:
    """Single-select fuzzy pick over ``subs``. Pre-renders ``--help``
    for every subcommand and exposes it via the preview pane."""
    rows = []
    for name, sub in subs:
        about = sub.get_short_help_str(limit=80) if hasattr(sub, "get_short_help_str") else ""
        rows.append((name, about))
    inputs = _align_columns(rows)

    # Preview: pre-render help once per subcommand, lookup at draw time.
    help_by_name: dict[str, str] = {}
    for name, sub in subs:
        ctx = click.Context(sub, info_name=name)
        try:
            help_by_name[name] = sub.get_help(ctx)
        except Exception as e:  # noqa: BLE001 — Click's help can raise
            help_by_name[name] = f"(no help: {e})"

    def preview(line: str) -> str:
        return help_by_name.get(_canonical_label(line), "")

    res = _native.pick(
        inputs,
        prompt="subcommand> ",
        headers=["pick a subcommand (Esc goes back; preview shows --help)"],
        highlight_line=True,
        theme=cfg.theme,
        preview=preview,
    )
    if res.cancelled or not res.selected:
        raise Cancelled
    return _canonical_label(res.selected[0])


def _args_loop(cmd: click.BaseCommand, cfg: Config) -> list[str]:
    """Args multi-select + value prompts, with re-entry into the picker
    if any value prompt cancels."""
    while True:
        params = _visible_params(cmd, cfg)
        if not params:
            return []
        try:
            chosen = _pick_args(params, cfg)
        except Cancelled:
            raise
        try:
            return _prompt_all_values(chosen, cfg)
        except Cancelled:
            # Cancelling a value prompt re-shows the args picker;
            # cancelling the args picker propagates further up.
            continue


def _visible_params(
    cmd: click.BaseCommand, cfg: Config
) -> list[click.Parameter]:
    """Drop hidden + auto-help/version + trigger-named params; sort
    arguments first then options, both in declaration order."""
    ctx = click.Context(cmd)
    triggers = set(cfg.triggers)
    out: list[click.Parameter] = []
    for p in cmd.get_params(ctx):
        if getattr(p, "hidden", False):
            continue
        if p.name in {"help", "version"}:
            continue
        if isinstance(p, click.Option):
            forms = set(p.opts) | set(p.secondary_opts)
            if forms & triggers:
                continue
        out.append(p)
    # Stable sort: arguments before options for clearer mental model.
    out.sort(key=lambda p: 0 if isinstance(p, click.Argument) else 1)
    return out


def _pick_args(
    params: list[click.Parameter], cfg: Config
) -> list[click.Parameter]:
    """Multi-select picker over the leaf command's params. Required
    params are locked-on (◆) and can't be Tab-toggled."""
    rows = [_param_columns(p) for p in params]
    inputs = _align_columns(rows)
    locked = [i for i, p in enumerate(params) if p.required]

    res = _native.pick(
        inputs,
        prompt="args> ",
        headers=[
            "Tab to mark args; Enter to accept (no marks = required only).",
            "Required args are locked on (◆) and can't be un-marked.",
            "Ctrl+S select all · Ctrl+R reset · Ctrl+T invert · Esc goes back.",
        ],
        multi=True,
        require_marks=True,
        locked=locked,
        highlight_line=True,
        theme=cfg.theme,
    )
    if res.cancelled:
        raise Cancelled

    chosen_labels = {_canonical_label(line) for line in res.selected}
    return [p for p in params if _param_label(p) in chosen_labels]


def _prompt_all_values(
    chosen: list[click.Parameter], cfg: Config
) -> list[str]:
    """Run a value prompt for each chosen param; return the assembled
    argv tail. Cancellations propagate as :class:`Cancelled`."""
    out: list[str] = []
    for p in chosen:
        pieces = _prompt_for_param(p, cfg)
        if pieces is not None:
            out.extend(pieces)
    return out


# ---------------------------------------------------------------------------
# Per-parameter value prompts
# ---------------------------------------------------------------------------


def _prompt_for_param(p: click.Parameter, cfg: Config) -> list[str] | None:
    """Drive the right kind of prompt for ``p``'s type/action."""
    label = _param_label(p)
    hint = _prefill_hint(p)
    hint_suffix = f" {hint}" if hint else ""

    # is_flag → no value prompt; just emit the flag once.
    if isinstance(p, click.Option) and p.is_flag:
        return [_arg_flag_form(p)]

    # count=True → "how many?" → emit N copies.
    if isinstance(p, click.Option) and p.count:
        flag = _arg_flag_form(p)
        n = _read_count(f"how many {flag}? (e.g. 3 for -vvv)")
        return [flag] * n

    # multiple=True → loop prompt; Esc stops, keeps collected.
    if getattr(p, "multiple", False):
        out: list[str] = []
        while True:
            try:
                v = _read_line(f"{label}{hint_suffix} (Enter on empty / Esc to stop): ")
            except Cancelled:
                break
            if not v:
                break
            out.extend(_arg_with_value(p, v))
        return out or None

    # Choice → fuzzy single-select.
    if isinstance(p.type, click.Choice):
        return _pick_choice(p, list(p.type.choices), cfg)

    # Path / File → file walker rooted at config-supplied path.
    walker_values = _walker_for_type(p, cfg)
    if walker_values is not None:
        return _pick_choice(p, walker_values, cfg)

    # nargs > 1 → loop through value-name slots.
    nargs = getattr(p, "nargs", 1)
    if nargs and nargs > 1:
        return _prompt_multivalue(p, nargs, label, hint_suffix)
    if nargs == -1:
        # Variadic positional — same as Append.
        out = []
        while True:
            try:
                v = _read_line(f"{label}{hint_suffix} (Enter on empty / Esc to stop): ")
            except Cancelled:
                break
            if not v:
                break
            out.extend(_arg_with_value(p, v))
        return out or None

    # Free-form: single line, with type-aware reprompt for IntRange/FloatRange.
    typed = _read_line(f"{label}{hint_suffix}: ")
    if not typed and not p.required:
        return None
    if not _validate_value(p, typed):
        return None  # validator already emitted the warning
    return _arg_with_value(p, typed)


def _prompt_multivalue(
    p: click.Parameter, nargs: int, label: str, hint_suffix: str
) -> list[str] | None:
    """Collect ``nargs`` separate value prompts. ``Tuple``-typed
    parameters use the per-slot type names as labels; otherwise we
    repeat the param label with a slot index."""
    slot_names: list[str] = []
    if isinstance(p.type, click.Tuple):
        slot_names = [t.name for t in p.type.types]
    collected: list[str] = []
    for i in range(nargs):
        slot = slot_names[i] if i < len(slot_names) else f"{label}[{i}]"
        try:
            typed = _read_line(f"{slot}{hint_suffix}: ")
        except Cancelled:
            if i == 0 and not p.required:
                return None
            raise
        if not typed:
            if i == 0 and not p.required:
                return None
            break
        collected.append(typed)
    if not collected:
        return None
    return _arg_with_values(p, collected)


def _pick_choice(
    p: click.Parameter, values: list[str], cfg: Config
) -> list[str] | None:
    label = _param_label(p)
    res = _native.pick(
        values,
        prompt=f"{label}> ",
        headers=[f"pick a value for {label}"],
        highlight_line=True,
        theme=cfg.theme,
    )
    if res.cancelled or not res.selected:
        if not p.required:
            return None
        raise Cancelled
    return _arg_with_value(p, res.selected[0])


# ---------------------------------------------------------------------------
# Walker selection by Click type
# ---------------------------------------------------------------------------


def _walker_for_type(p: click.Parameter, cfg: Config) -> list[str] | None:
    """For ``Path``/``File`` types, populate the picker via the file
    walker. Returns ``None`` for non-path types so the caller falls
    through to the line editor."""
    t = p.type
    if isinstance(t, click.Path):
        all_paths = _native.walk_files(
            cfg.walker_root,
            files=t.file_okay,
            dirs=t.dir_okay,
            hidden=cfg.walker_hidden,
        )
        if getattr(t, "executable", False):
            all_paths = [pp for pp in all_paths if _is_executable(pp)]
        return all_paths
    if isinstance(t, click.File):
        # File reads/writes; picker just gives a path. Click opens.
        return _native.walk_files(
            cfg.walker_root,
            files=True,
            dirs=False,
            hidden=cfg.walker_hidden,
        )
    return None


def _is_executable(path: str) -> bool:
    try:
        st = os.stat(path)
    except OSError:
        return False
    return bool(st.st_mode & 0o111)


# ---------------------------------------------------------------------------
# Validation (IntRange / FloatRange)
# ---------------------------------------------------------------------------


def _validate_value(p: click.Parameter, value: str) -> bool:
    """Lightweight client-side validation for the few types where it
    saves a re-edit-loop round trip (range types). Anything else we
    let Click validate at parse time. Returns False if the value
    failed and we should skip emitting it."""
    if isinstance(p.type, click.IntRange):
        try:
            n = int(value)
        except ValueError:
            sys.stderr.write(f"pluck-click: {value!r} is not an integer; skipping\n")
            return False
        if p.type.min is not None and n < p.type.min:
            sys.stderr.write(
                f"pluck-click: {n} below min {p.type.min}; skipping\n"
            )
            return False
        if p.type.max is not None and n > p.type.max:
            sys.stderr.write(
                f"pluck-click: {n} above max {p.type.max}; skipping\n"
            )
            return False
    if isinstance(p.type, click.FloatRange):
        try:
            n = float(value)
        except ValueError:
            sys.stderr.write(f"pluck-click: {value!r} is not a number; skipping\n")
            return False
        if p.type.min is not None and n < p.type.min:
            sys.stderr.write(
                f"pluck-click: {n} below min {p.type.min}; skipping\n"
            )
            return False
        if p.type.max is not None and n > p.type.max:
            sys.stderr.write(
                f"pluck-click: {n} above max {p.type.max}; skipping\n"
            )
            return False
    return True


# ---------------------------------------------------------------------------
# Display helpers
# ---------------------------------------------------------------------------


def _param_columns(p: click.Parameter) -> tuple[str, str, str]:
    """Build the (display, tag, help) tuple for the args picker."""
    tag = "[req]" if p.required else "[opt]"
    if getattr(p, "deprecated", False):
        tag = f"[deprecated, {tag[1:]}"
    help_text = getattr(p, "help", "") or ""
    display = _param_label(p)
    # Fold aliases into matchable text so `-i`/`--input` both find
    # the same row when typed.
    if isinstance(p, click.Option):
        all_forms = list(p.opts) + list(p.secondary_opts)
        if len(all_forms) > 1:
            primary = display
            extras = [f for f in all_forms if f != primary]
            display = f"{primary} ({', '.join(extras)})"
    return display, tag, help_text


def _param_label(p: click.Parameter) -> str:
    """Canonical first-column label. For options: prefer ``--long``,
    fall back to ``-x``. For arguments: ``<METAVAR>`` or ``<NAME>``."""
    if isinstance(p, click.Argument):
        meta = (p.metavar or p.name or "").upper()
        return f"<{meta}>"
    # Option
    if p.opts:
        return p.opts[0]
    if p.secondary_opts:
        return p.secondary_opts[0]
    return f"--{p.name}"


def _arg_flag_form(p: click.Parameter) -> str:
    """Return the flag form for an Option (e.g. ``--name`` or ``-x``)."""
    if isinstance(p, click.Option):
        if p.opts:
            return p.opts[0]
        if p.secondary_opts:
            return p.secondary_opts[0]
    return f"--{p.name}"


def _arg_with_value(p: click.Parameter, value: str) -> list[str]:
    """Build the argv slice for a single value of ``p``."""
    if isinstance(p, click.Argument):
        return [value]
    return [_arg_flag_form(p), value]


def _arg_with_values(p: click.Parameter, values: list[str]) -> list[str]:
    """Build the argv slice for multiple values of ``p``."""
    if isinstance(p, click.Argument):
        return values[:]
    return [_arg_flag_form(p), *values]


def _prefill_hint(p: click.Parameter) -> str | None:
    """``[required; default: X; env $V=Y; range: a..b]``-style suffix
    appended to the prompt label."""
    bits: list[str] = []
    if p.required:
        bits.append("required")
    default = p.default if not callable(p.default) else None
    if default not in (None, ()):
        bits.append(f"default: {default}")
    envvar = getattr(p, "envvar", None)
    if isinstance(envvar, str):
        envs = [envvar]
    elif isinstance(envvar, (list, tuple)):
        envs = list(envvar)
    else:
        envs = []
    for v in envs:
        val = os.environ.get(v)
        bits.append(f"env ${v}={val}" if val else f"env ${v}")
    if isinstance(p.type, (click.IntRange, click.FloatRange)):
        lo = p.type.min if p.type.min is not None else "-∞"
        hi = p.type.max if p.type.max is not None else "+∞"
        bits.append(f"range: {lo}..{hi}")
    if not bits:
        return None
    return f"[{'; '.join(bits)}]"


def _align_columns(rows: list[tuple[str, ...]]) -> list[str]:
    """Pad each non-final column to the rune-width max + 2 spaces.
    Capped at 40 cols so one outlier doesn't push others off-screen.
    Last column isn't padded."""
    MAX_W = 40
    if not rows:
        return []
    n = len(rows[0])
    if n <= 1:
        return [r[0] if r else "" for r in rows]
    if not all(len(r) == n for r in rows):
        return ["  ".join(r) for r in rows]
    widths = [0] * (n - 1)
    for r in rows:
        for i in range(n - 1):
            widths[i] = max(widths[i], len(r[i]))
    widths = [min(w, MAX_W) for w in widths]
    out: list[str] = []
    for r in rows:
        parts: list[str] = []
        for i, cell in enumerate(r):
            if i < n - 1:
                pad = max(2, widths[i] + 2 - len(cell))
                parts.append(cell + " " * pad)
            else:
                parts.append(cell)
        out.append("".join(parts))
    return out


def _canonical_label(line: str) -> str:
    """Strip the ``\tabout`` suffix and ``(alias, …)`` parens from a
    picker output line to recover the canonical first token."""
    first_col = line.split("\t", 1)[0]
    parts = first_col.split()
    return parts[0] if parts else first_col


# ---------------------------------------------------------------------------
# Confirmation step
# ---------------------------------------------------------------------------


def _confirm_or_exit(argv: list[str]) -> None:
    preview = _native.shell_format(argv)
    sys.stderr.write("\n")
    sys.stderr.write("pluck-click: about to run:\n")
    sys.stderr.write(f"  {preview}\n")
    try:
        answer = _read_line("run? [y/N]: ")
    except Cancelled:
        sys.stderr.write("pluck-click: aborted\n")
        sys.exit(0)
    if answer.strip().lower() not in ("y", "yes"):
        sys.stderr.write("pluck-click: aborted\n")
        sys.exit(0)


# ---------------------------------------------------------------------------
# Line editor + count prompt
# ---------------------------------------------------------------------------


def _read_line(prompt: str) -> str:
    """Read one line from the controlling TTY. Esc / Ctrl-C raise
    :class:`Cancelled`. Falls back to ``input()`` when /dev/tty is
    unavailable (e.g. on Windows)."""
    sys.stderr.write(prompt)
    sys.stderr.flush()
    try:
        return input()
    except (EOFError, KeyboardInterrupt) as e:
        raise Cancelled from e


def _read_count(prompt: str) -> int:
    """Empty input → 1. Re-prompt on parse failure."""
    while True:
        s = _read_line(f"{prompt}: ").strip()
        if not s:
            return 1
        try:
            return int(s)
        except ValueError:
            sys.stderr.write("  not a number, try again\n")
