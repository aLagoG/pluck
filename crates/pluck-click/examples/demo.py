"""Demo Click CLI driven through pluck-click's picker.

Build the wheel and install:

    cd crates/pluck-click
    PATH="$HOME/Library/Python/3.9/bin:$PATH" maturin develop --release

Then either:

    python examples/demo.py greet --name=World --loud   # normal Click
    python examples/demo.py interactive                  # picker
    python examples/demo.py --interactive                # picker
    CLICK_TUI=1 python examples/demo.py                  # picker via env var

Subcommands `greet`, `add`, `list` exercise different param shapes
(required/optional, flags, count, multiple/Append, IntRange, Choice,
Path) so the picker has interesting things to show.
"""

from __future__ import annotations

import pathlib

import click
import click_tui


@click.group()
def cli() -> None:
    """Demo CLI for pluck-click."""


@cli.command()
@click.option("--name", required=True, help="The person to greet.")
@click.option("--loud", is_flag=True, help="Shout the greeting.")
@click.option(
    "--suffix",
    multiple=True,
    help="Suffix appended after each greeting; pass multiple times.",
)
def greet(name: str, loud: bool, suffix: tuple[str, ...]) -> None:
    """Print a greeting to someone."""
    msg = f"Hello, {name}{''.join(suffix)}"
    click.echo(msg.upper() + "!" if loud else msg)


@cli.command()
@click.argument("a", type=int)
@click.argument("b", type=int)
def add(a: int, b: int) -> None:
    """Add two integers."""
    click.echo(a + b)


@cli.command()
@click.option(
    "--format",
    "fmt",
    type=click.Choice(["json", "yaml", "toml"]),
    default="json",
    help="Output format.",
)
@click.option(
    "--out",
    type=click.Path(file_okay=True, dir_okay=False),
    help="Write to this file instead of stdout.",
)
@click.option(
    "--limit",
    type=click.IntRange(1, 100),
    default=3,
    help="How many entries to print.",
)
def list_cmd(fmt: str, out: str | None, limit: int) -> None:
    """Print a list in one of several formats."""
    items = ["alpha", "beta", "gamma", "delta", "epsilon"][:limit]
    if fmt == "json":
        body = "[" + ", ".join(f'"{i}"' for i in items) + "]\n"
    elif fmt == "yaml":
        body = "\n".join(f"- {i}" for i in items) + "\n"
    else:
        body = "items = [" + ", ".join(f'"{i}"' for i in items) + "]\n"
    if out:
        pathlib.Path(out).write_text(body)
    else:
        click.echo(body, nl=False)


# Click registers commands by their function name; `list` is a builtin
# so the function is `list_cmd` — register it as `list` for users.
cli.commands["list"] = cli.commands.pop("list-cmd")


if __name__ == "__main__":
    click_tui.run(cli)
