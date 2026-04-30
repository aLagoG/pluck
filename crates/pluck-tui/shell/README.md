# Vendored fzf shell integration scripts

These five files come from the upstream
[`junegunn/fzf`](https://github.com/junegunn/fzf) checkout — the
key-binding + completion scripts emitted when the user runs
`pluck --bash`, `pluck --zsh`, or `pluck --fish`.

We embed them at build time via `include_str!` from
`crates/pluck-tui/src/shell_scripts.rs`. The vendored copies have
been renamed in-place from upstream's `fzf`-prefixed identifiers
to `pluck`-prefixed ones — function names (`__fzf_*` → `__pluck_*`),
env vars (`FZF_*` → `PLUCK_*`), bare `fzf` binary calls → `pluck`,
and local variables (`fzf_query`, `fzf_opts`, `fzf_default_completion`,
…). The renaming is done at vendor time, not at emit time, so the
files on disk are the actual scripts users see.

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
checkout *and re-run the rename pass* — the perl invocation that
did the original rename:

```bash
cp ../../../fzf/shell/key-bindings.{bash,zsh,fish} shell/
cp ../../../fzf/shell/completion.{bash,zsh} shell/
cp ../../../fzf/LICENSE shell/LICENSE.fzf

# Re-rename in-place — order matters (longest pattern first).
for f in shell/*.{bash,zsh,fish}; do
  perl -i -pe '
    s/\bFZF_/PLUCK_/g;
    s/\b__fzf/__pluck/g;
    s/\b_fzf/_pluck/g;
    s/\bfzf_/pluck_/g;
    s/\bfzf\b/pluck/g;
    s/Fzf/Pluck/g;
  ' "$f"
done

# Drop upstream's 5-line ASCII-art "fzf" logo header + the
# trailing blank-comment line. The renaming pass handled the body;
# the logo is purely visual and doesn't survive the rename.
for f in shell/*.{bash,zsh,fish}; do
  tail -n +6 "$f" > "$f.tmp" && mv "$f.tmp" "$f"
  head -1 "$f" | grep -q "^#$" && { tail -n +2 "$f" > "$f.tmp" && mv "$f.tmp" "$f"; }
done
```

Run `cargo test -p pluck-tui -p pluck` afterwards — the integration
test `bash_emits_key_bindings_script` asserts the emitted output
contains `pluck` and not bare `fzf`.
