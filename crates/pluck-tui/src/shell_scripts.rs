//! Shell key-binding + completion scripts emitted by `--bash`,
//! `--zsh`, `--fish`. Vendored from upstream fzf into
//! `crates/pluck-tui/shell/` and renamed in-place from `fzf`
//! identifiers to `pluck` (see `shell/README.md` for the
//! provenance + MIT attribution + refresh procedure).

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
    println!("### {label} ###");
    println!("{}", script.trim());
    println!("### end: {label} ###");
}
