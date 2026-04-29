//! Shell key-binding + completion scripts emitted by `--bash`,
//! `--zsh`, `--fish`. Embedded at build time from the upstream fzf
//! checkout in this repo; on emit we rewrite the binary references
//! from `fzf` to `fuzzy-tui` so the scripts call us.

pub const BASH_KEY_BINDINGS: &str =
    include_str!("../../../fzf-0.72.0/shell/key-bindings.bash");
pub const BASH_COMPLETION: &str =
    include_str!("../../../fzf-0.72.0/shell/completion.bash");
pub const ZSH_KEY_BINDINGS: &str =
    include_str!("../../../fzf-0.72.0/shell/key-bindings.zsh");
pub const ZSH_COMPLETION: &str =
    include_str!("../../../fzf-0.72.0/shell/completion.zsh");
pub const FISH_KEY_BINDINGS: &str =
    include_str!("../../../fzf-0.72.0/shell/key-bindings.fish");

pub fn print_shell_script(label: &str, script: &str) {
    let renamed = script.replace("fzf", "fuzzy-tui");
    println!("### {label} ###");
    println!("{}", renamed.trim());
    println!("### end: {label} ###");
}
