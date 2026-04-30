"""click-tui — drop a fuzzy-finding TUI in front of any Click CLI.

Currently a stub. See ``ROADMAP.md`` (in the crate dir) for the
implementation plan. The intended public surface is::

    import click
    import click_tui

    @click.command()
    @click.option("--name", required=True)
    def hello(name):
        click.echo(f"Hello, {name}")

    if __name__ == "__main__":
        click_tui.run(hello)

Triggers (default):

* ``mycli interactive``
* ``mycli --interactive``
* ``mycli -i``
* ``CLICK_TUI=1 mycli``

Fall through to Click's normal parse otherwise.
"""

from typing import Any

# The cdylib is bundled as a submodule by maturin
# (`module-name = "click_tui.click_tui_native"` in pyproject.toml).
# Imported lazily so `import click_tui` works even before the
# native module is built.
try:
    from . import click_tui_native as _native  # type: ignore[attr-defined]
except ImportError:
    _native = None  # type: ignore[assignment]


def run(cli: Any) -> Any:
    """Drive ``cli`` (a ``click.BaseCommand``) through the picker.

    Stub for now — returns ``cli`` unchanged. Real implementation
    arrives in phase 2 of the roadmap.
    """
    return cli
