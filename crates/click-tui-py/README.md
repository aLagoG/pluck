# click-tui

Drop a fuzzy-finding TUI in front of any [Click](https://click.palletsprojects.com/)
CLI. Sister project to [`clap-tui`](../clap-tui) (the Rust/clap
equivalent); shares the picker engine via PyO3.

**Status: planning + scaffolding only.** See `ROADMAP.md` for the
feature plan and implementation phases.

## Intended use

```python
import click
import click_tui

@click.command()
@click.option("--name", required=True)
@click.option("--loud", is_flag=True)
def hello(name, loud):
    msg = f"Hello, {name}"
    click.echo(msg.upper() + "!" if loud else msg)

if __name__ == "__main__":
    click_tui.run(hello)
```

Run normally:

```
hello --name=World --loud
```

Drop into the picker by any of:

```
hello interactive
hello --interactive
hello -i
CLICK_TUI=1 hello
```

## Install (once implemented)

```
pip install maturin click
cd crates/click-tui-py
maturin develop --release
```

## Layout

* `src/lib.rs` — PyO3 cdylib (`click_tui_native`); thin wrapper over
  `fuzzy_tui::tui::run` and friends.
* `python/click_tui/` — pure-Python module bundled in the wheel;
  Click introspection + picker orchestration.
* `ROADMAP.md` — feature inventory, mapping vs `clap-tui`, and
  implementation phases.
