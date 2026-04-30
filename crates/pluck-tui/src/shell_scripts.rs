//! Shell key-binding + completion scripts emitted by `--bash`,
//! `--zsh`, `--fish`. Vendored verbatim from upstream fzf into
//! `crates/pluck-tui/shell/` (see `shell/README.md` for the
//! provenance + MIT attribution); on emit we rewrite the binary
//! references from `fzf` to `pluck` so the scripts call us.

pub const BASH_KEY_BINDINGS: &str =
    include_str!("../shell/key-bindings.bash");
pub const BASH_COMPLETION: &str =
    include_str!("../shell/completion.bash");
pub const ZSH_KEY_BINDINGS: &str =
    include_str!("../shell/key-bindings.zsh");
pub const ZSH_COMPLETION: &str =
    include_str!("../shell/completion.zsh");
pub const FISH_KEY_BINDINGS: &str =
    include_str!("../shell/key-bindings.fish");

pub fn print_shell_script(label: &str, script: &str) {
    let renamed = script.replace("fzf", "pluck");
    println!("### {label} ###");
    println!("{}", renamed.trim());
    println!("### end: {label} ###");
}
