# pluck-click

Drop a fuzzy-finding TUI in front of any [Click](https://click.palletsprojects.com/)
CLI. Sister project to [`pluck-clap`](../pluck-clap) (the Rust/clap
equivalent); shares the picker engine via PyO3.

**Status: v1 shipped.** See `ROADMAP.md` for the feature inventory
and what's still ❌.

## Intended use

```python
import click
import pluck_click

@click.command()
@click.option("--name", required=True)
@click.option("--loud", is_flag=True)
def hello(name, loud):
    msg = f"Hello, {name}"
    click.echo(msg.upper() + "!" if loud else msg)

if __name__ == "__main__":
    pluck_click.run(hello)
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

## Install

```
pip install maturin click
cd crates/pluck-click
maturin develop --release
```

Then run the bundled demo:

```
python examples/demo.py interactive
python examples/demo.py --interactive
CLICK_TUI=1 python examples/demo.py
```

## Layout

* `src/lib.rs` — PyO3 cdylib (`pluck_click_native`); thin wrapper over
  `pluck_tui::tui::run` and friends.
* `python/pluck_click/` — pure-Python module bundled in the wheel;
  Click introspection + picker orchestration.
* `ROADMAP.md` — feature inventory, mapping vs `pluck-clap`, and
  implementation phases.
