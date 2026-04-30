# Vendored fzf shell integration scripts

These five files come verbatim from the upstream
[`junegunn/fzf`](https://github.com/junegunn/fzf) checkout — the
key-binding + completion scripts emitted when the user runs
`pluck --bash`, `pluck --zsh`, or `pluck --fish`.

We embed them at build time via `include_str!` from
`crates/pluck-tui/src/shell_scripts.rs` and rewrite the literal
`fzf` → `pluck` on emit so the scripts call our binary.

Vendored (rather than `include_str!`-ing the upstream `fzf/`
checkout) so the build doesn't depend on having the upstream tree
present locally.

## Files

| File | Source |
|---|---|
| `key-bindings.bash` | `fzf/shell/key-bindings.bash` |
| `key-bindings.zsh` | `fzf/shell/key-bindings.zsh` |
| `key-bindings.fish` | `fzf/shell/key-bindings.fish` |
| `completion.bash` | `fzf/shell/completion.bash` |
| `completion.zsh` | `fzf/shell/completion.zsh` |

## License

The upstream fzf project is MIT-licensed. The verbatim copy of
fzf's `LICENSE` lives next to the scripts as `LICENSE.fzf`. Our
own `LICENSE` (MIT) at the workspace root applies to the rest of
the codebase.

## Updating

When pulling in newer fzf versions, refresh from the upstream
checkout:

```bash
cp ../../../fzf/shell/key-bindings.{bash,zsh,fish} shell/
cp ../../../fzf/shell/completion.{bash,zsh} shell/
cp ../../../fzf/LICENSE shell/LICENSE.fzf
```

Run `cargo test -p pluck-tui` afterwards — the integration test
asserts the rewritten output contains `pluck` and not `fzf`.
