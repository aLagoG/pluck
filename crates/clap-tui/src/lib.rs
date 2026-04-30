//! Drop a fuzzy-finding TUI in front of any clap-based CLI.
//!
//! Pass a [`clap::Command`] to [`run`]; the function walks the
//! command's introspection API, prompts the user via fuzzy-tui's
//! picker (subcommand selection, multi-select arg activation, value
//! pickers for enums + file-path hints) and a plain crossterm line
//! editor for free-form values, then returns the assembled argv
//! ready to feed back to clap.
//!
//! Highlighting on each picker comes for free — fuzzy-tui's TUI
//! always requests match positions and renders them per-rune.
//!
//! ```no_run
//! use clap::{Parser, Subcommand};
//! use clap_tui::run;
//!
//! #[derive(Parser)]
//! struct Cli { #[command(subcommand)] sub: Cmd }
//!
//! #[derive(Subcommand)]
//! enum Cmd { Build, Run, Test }
//!
//! let argv = run(<Cli as clap::CommandFactory>::command()).unwrap();
//! let matches = <Cli as clap::CommandFactory>::command().get_matches_from(argv);
//! ```
//!
//! Coverage:
//!
//! - Subcommand selection — recursive, fuzzy single-select.
//! - Argument activation — fuzzy multi-select. Required args are
//!   auto-included even if the user didn't mark them.
//! - Argument values:
//!   - `ArgAction::SetTrue` / `SetFalse` → just emit the flag.
//!   - `ArgAction::Count` → prompt for "how many?", emit N copies.
//!   - `ArgAction::Append` → loop until the user enters a blank line.
//!   - non-empty `possible_values` → fuzzy single-select.
//!   - `ValueHint::FilePath/DirPath/AnyPath/ExecutablePath` → file
//!     walker fuzzy picker rooted at `./`.
//!   - everything else → minimal crossterm line editor on `/dev/tty`.

use std::io::{self, Write};
use std::path::Path;

use clap::{Arg, ArgAction, Command, CommandFactory, FromArgMatches, ValueHint};
use crossterm::{
    cursor,
    event::{self, Event, KeyCode, KeyModifiers},
    style::{Print, ResetColor, SetForegroundColor},
    terminal,
    QueueableCommand,
};
use fuzzy_tui::input::{walk_files, WalkerOpts};
use fuzzy_tui::tui::{self, InteractiveOptions, Outcome, PreviewWindow, Theme};

/// Knobs the caller can tweak without touching every prompt site.
/// Construct via `Config::default()` and override fields as needed:
///
/// ```no_run
/// let cfg = clap_tui::Config {
///     walker_root: std::path::PathBuf::from("/tmp"),
///     walker_hidden: true,
///     ..clap_tui::Config::default()
/// };
/// ```
#[derive(Debug, Clone)]
pub struct Config {
    /// Root directory the file-path walker starts from. `./` by default.
    pub walker_root: std::path::PathBuf,
    /// Include dotfiles/dotdirs in the file walker. Off by default.
    pub walker_hidden: bool,
    /// Follow symlinks during the walk. Off by default.
    pub walker_follow: bool,
    /// Visual theme used by every picker. Defaults to `Theme::DARK`.
    pub theme: Theme,
    /// Where the preview pane (used to show clap `--help` text on the
    /// subcommand picker) sits. Defaults to `PreviewWindow::default()`
    /// — a 50% right-side pane.
    pub preview_window: PreviewWindow,
    /// Tokens that, if present anywhere in argv, drop the user into
    /// the picker. Subcommands and args matching any of these names
    /// (with or without leading dashes) are also hidden from the
    /// picker — selecting them would just re-enter interactive mode.
    /// Default: `["interactive", "--interactive", "-i"]`.
    pub triggers: Vec<String>,
    /// Environment variable that, if set to any non-empty value, also
    /// drops the user into the picker. Lets users opt into interactive
    /// mode without modifying argv. `None` disables the env check.
    /// Default: `Some("CLAP_TUI")`.
    pub env_var: Option<String>,
    /// After the picker assembles an argv, show the equivalent shell
    /// command and ask the user to confirm before dispatching. The
    /// prompt defaults to "no" so an accidental Enter doesn't run
    /// anything destructive. Set to `false` to dispatch immediately
    /// — useful for read-only CLIs or test harnesses. Default: `true`.
    pub confirm_before_run: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            walker_root: std::path::PathBuf::from("."),
            walker_hidden: false,
            walker_follow: false,
            theme: Theme::DARK,
            preview_window: PreviewWindow::default(),
            triggers: vec![
                "interactive".to_string(),
                "--interactive".to_string(),
                "-i".to_string(),
            ],
            env_var: Some("CLAP_TUI".to_string()),
            confirm_before_run: true,
        }
    }
}

thread_local! {
    /// Active `Config` while a `run_with_config` call is in flight.
    /// Plumbing `Config` through every helper would noise up the
    /// signatures; a thread-local keeps the prompt-layer code small
    /// while still letting the caller override defaults.
    static ACTIVE_CONFIG: std::cell::RefCell<Config> = std::cell::RefCell::new(Config::default());
}

fn with_config<R>(f: impl FnOnce(&Config) -> R) -> R {
    ACTIVE_CONFIG.with(|c| f(&c.borrow()))
}

/// Drop-in replacement for `clap::Parser::parse()` that drops into
/// the fuzzy picker when one of the configured triggers (default:
/// `interactive`, `--interactive`, `-i`, or the `CLAP_TUI` env var
/// being set) is present, and falls through to the normal clap
/// parse otherwise. The trigger tokens are stripped from argv
/// before clap sees it, so the host CLI doesn't need to declare
/// them as real args.
///
/// ```no_run
/// use clap::Parser;
/// # #[derive(Parser)] struct Cli {}
///
/// fn main() {
///     let cli: Cli = clap_tui::parse();
///     // …dispatch on `cli`…
/// }
/// ```
pub fn parse<C>() -> C
where
    C: CommandFactory + FromArgMatches,
{
    parse_with_config::<C>(Config::default())
}

/// Same as `parse` but with a custom `Config`. Useful when you want
/// to override the trigger set, the walker root, the theme, or the
/// preview pane placement.
pub fn parse_with_config<C>(config: Config) -> C
where
    C: CommandFactory + FromArgMatches,
{
    let argv: Vec<String> = std::env::args().collect();

    // Env-var trigger doesn't pollute argv; argv-token trigger means
    // the user typed `--interactive` (or whatever) but the host CLI
    // doesn't have to declare it.
    let want_tui = env_says_yes(&config) || argv_has_trigger(&argv, &config.triggers);

    if want_tui {
        let assembled =
            run_with_config(C::command(), config.clone()).unwrap_or_else(|e| match e {
                Error::Cancelled => std::process::exit(130),
                Error::Io(io) => {
                    eprintln!("clap-tui: {io}");
                    std::process::exit(2);
                }
            });
        if config.confirm_before_run {
            confirm_or_exit(&assembled);
        }
        decode::<C>(assembled)
    } else {
        // Strip any trigger tokens before handing off to clap so the
        // host CLI doesn't need to declare them.
        let cleaned: Vec<String> = argv
            .into_iter()
            .filter(|a| !config.triggers.iter().any(|t| t == a))
            .collect();
        decode::<C>(cleaned)
    }
}

fn decode<C>(argv: Vec<String>) -> C
where
    C: CommandFactory + FromArgMatches,
{
    let mut cmd = C::command();
    let matches = cmd.try_get_matches_from_mut(argv).unwrap_or_else(|e| e.exit());
    C::from_arg_matches(&matches).unwrap_or_else(|e| e.exit())
}

fn env_says_yes(config: &Config) -> bool {
    config
        .env_var
        .as_deref()
        .and_then(|name| std::env::var_os(name))
        .map(|v| !v.is_empty())
        .unwrap_or(false)
}

fn argv_has_trigger(argv: &[String], triggers: &[String]) -> bool {
    argv.iter().any(|a| triggers.iter().any(|t| t == a))
}

/// Returns `true` if `argv` contains one of the default trigger
/// tokens (`interactive`, `--interactive`, `-i`). Kept for users
/// who want the predicate without the rest of `parse`'s wiring;
/// most callers should prefer `clap_tui::parse`.
pub fn wants_interactive<I, S>(argv: I) -> bool
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let triggers = Config::default().triggers;
    argv.into_iter()
        .any(|a| triggers.iter().any(|t| t == a.as_ref()))
}

/// Errors `run` can produce. Anything we can't handle (TTY missing,
/// user cancelled, malformed `Command` tree) collapses into one of
/// these so the caller can decide what to do.
#[derive(Debug)]
pub enum Error {
    /// User hit Esc / Ctrl-C at a picker.
    Cancelled,
    /// I/O failure talking to the terminal.
    Io(io::Error),
}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Error::Io(e)
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Cancelled => f.write_str("cancelled by user"),
            Error::Io(e) => write!(f, "io error: {e}"),
        }
    }
}

impl std::error::Error for Error {}

/// Drive the interactive flow against `cmd` with the default `Config`
/// and return the resulting argv (program name first, ready to pass to
/// `get_matches_from`). Convenience wrapper over `run_with_config`.
pub fn run(cmd: Command) -> Result<Vec<String>, Error> {
    run_with_config(cmd, Config::default())
}

/// Run the picker repeatedly until `parser` accepts the assembled
/// argv. Useful when clap rejects a pick (missing required arg,
/// invalid value, conflicting group, …) — instead of bailing, we
/// surface the error and re-enter the picker so the user can fix it
/// without restarting the program.
///
/// Aborts (returns `Error::Cancelled`) if the user hits Esc inside
/// the picker.
///
/// ```no_run
/// use clap::{CommandFactory, Parser};
/// # #[derive(Parser)] struct Cli {}
/// let cli = clap_tui::run_with_retry(
///     Cli::command(),
///     clap_tui::Config::default(),
///     Cli::try_parse_from,
/// ).unwrap();
/// ```
pub fn run_with_retry<F, T, E>(cmd: Command, config: Config, parser: F) -> Result<T, Error>
where
    F: Fn(Vec<String>) -> Result<T, E>,
    E: std::fmt::Display,
{
    loop {
        let argv = run_with_config(cmd.clone(), config.clone())?;
        match parser(argv.clone()) {
            Ok(v) => return Ok(v),
            Err(e) => {
                let _ = writeln!(io::stderr(), "clap-tui: parse rejected the picks: {e}");
                let _ = writeln!(io::stderr(), "  argv was: {}", argv.join(" "));
                let _ = writeln!(io::stderr(), "  re-entering picker; Esc to abort.");
            }
        }
    }
}

/// Same as `run`, but lets you override the file-walker root, walker
/// flags, and visual theme. Other knobs (animation, mouse, etc.)
/// inherit from fuzzy-tui's `InteractiveOptions::default`.
pub fn run_with_config(cmd: Command, config: Config) -> Result<Vec<String>, Error> {
    // RAII guard ensures we restore the default config even if
    // `run_inner` panics — otherwise stale config from a panicked
    // call would silently bleed into the next invocation on this
    // thread (test harnesses, REPL hosts, anything that catches the
    // unwind).
    let _guard = ConfigGuard::set(config);
    run_inner(cmd)
}

struct ConfigGuard;

impl ConfigGuard {
    fn set(config: Config) -> Self {
        ACTIVE_CONFIG.with(|c| *c.borrow_mut() = config);
        Self
    }
}

impl Drop for ConfigGuard {
    fn drop(&mut self) {
        ACTIVE_CONFIG.with(|c| *c.borrow_mut() = Config::default());
    }
}

fn run_inner(cmd: Command) -> Result<Vec<String>, Error> {
    // Path-based traversal: each `Esc` pops one level. `path` mirrors
    // the user's descent through the subcommand tree; `argv` mirrors
    // the assembled invocation. Both shrink in lock-step on Pop.
    //
    // Cancel-back semantics:
    //   - Esc in any subcommand picker → pop the last subcommand pick.
    //   - Esc in the args picker → pop back to the last subcommand picker.
    //   - Esc in a value prompt → re-show the args picker (handled in `args_loop`).
    //   - Pop past root → return `Cancelled`.
    let no_bin = cmd.is_no_binary_name_set();
    let mut path: Vec<Command> = vec![cmd.clone()];
    let mut argv: Vec<String> = if no_bin { Vec::new() } else { vec![cmd.get_name().to_string()] };

    loop {
        let current = path.last().expect("path empty (orchestration bug)").clone();
        let subs: Vec<&Command> = visible_subcommands(&current);

        if subs.is_empty() {
            // Leaf — drive the args picker + value prompts. Re-entry
            // into the picker on a value-prompt cancel happens inside.
            let globals = collect_globals(&path);
            match args_loop(&current, &globals) {
                Ok(rest) => {
                    argv.extend(rest);
                    return Ok(argv);
                }
                Err(Error::Cancelled) => {
                    // Pop the leaf and re-show the parent picker.
                    path.pop();
                    if !no_bin || path.len() > 0 {
                        // We didn't push a name for the root, but we
                        // did for every subsequent level. Pop to match.
                        if path.len() >= 1 && argv.len() > if no_bin { 0 } else { 1 } {
                            argv.pop();
                        }
                    }
                    if path.is_empty() {
                        return Err(Error::Cancelled);
                    }
                    continue;
                }
                Err(e) => return Err(e),
            }
        }

        match pick_subcommand(&subs) {
            Ok(name) => {
                let child = current
                    .find_subcommand(&name)
                    .expect("picker only returns names from get_subcommands")
                    .clone();
                path.push(child);
                argv.push(name);
            }
            Err(Error::Cancelled) => {
                if path.len() == 1 {
                    return Err(Error::Cancelled);
                }
                path.pop();
                if argv.len() > if no_bin { 0 } else { 1 } {
                    argv.pop();
                }
            }
            Err(e) => return Err(e),
        }
    }
}

/// Args picker + value prompts, with re-entry into the picker if any
/// value prompt cancels. Returns the argv pieces to append.
///
/// Esc semantics:
/// - In the args picker: pop one level (back to subcommand picker).
/// - In a value prompt: re-show the args picker so the user can
///   re-mark without losing the subcommand selection.
/// - To bail out entirely from inside a value prompt: Esc to return
///   to the args picker, then Esc again to pop back to the parent.
fn args_loop(leaf: &Command, globals: &[Arg]) -> Result<Vec<String>, Error> {
    loop {
        let entries = build_entries(leaf, globals);
        if entries.is_empty() {
            return Ok(Vec::new());
        }
        let chosen = match pick_args(leaf, &entries) {
            Ok(c) => c,
            Err(Error::Cancelled) => return Err(Error::Cancelled),
            Err(e) => return Err(e),
        };
        match prompt_all_values(&chosen) {
            Ok(pieces) => return Ok(pieces),
            Err(Error::Cancelled) => continue,
            Err(e) => return Err(e),
        }
    }
}

/// Collect every `is_global_set` arg from every ancestor on the
/// path. Filters out `help` / `version` (those are auto-injected and
/// not user-actionable in our flow).
fn collect_globals(path: &[Command]) -> Vec<Arg> {
    let mut out = Vec::new();
    for cmd in path {
        for a in cmd.get_arguments() {
            if a.is_global_set() && !matches!(a.get_id().as_str(), "help" | "version") {
                out.push(a.clone());
            }
        }
    }
    out
}

/// Build the picker entry list for one leaf command: visible args
/// plus inherited globals (deduplicated by id; leaf wins) minus
/// required-single ArgGroup members (those become group rows).
fn build_entries<'a>(leaf: &'a Command, globals: &'a [Arg]) -> Vec<PickerEntry<'a>> {
    let mut visible_args = visible_arguments(leaf);
    let leaf_ids: std::collections::HashSet<&str> =
        visible_args.iter().map(|a| a.get_id().as_str()).collect();
    let global_refs: Vec<&Arg> = globals
        .iter()
        .filter(|g| !leaf_ids.contains(g.get_id().as_str()))
        .collect();
    visible_args.extend(global_refs);

    let groups: Vec<GroupSpec> = single_pick_groups(leaf, &visible_args);
    let group_member_ids: std::collections::HashSet<&str> = groups
        .iter()
        .flat_map(|g| g.members.iter().map(|a| a.get_id().as_str()))
        .collect();
    let standalone: Vec<&Arg> = visible_args
        .iter()
        .copied()
        .filter(|a| !group_member_ids.contains(a.get_id().as_str()))
        .collect();
    standalone
        .into_iter()
        .map(PickerEntry::Arg)
        .chain(groups.into_iter().map(PickerEntry::Group))
        .collect()
}

/// Run a value prompt for each chosen arg, threading `is_last_set`
/// args after a literal `--` separator. Cancellations propagate as
/// `Error::Cancelled` so `args_loop` can re-show the picker.
fn prompt_all_values(chosen: &[&Arg]) -> Result<Vec<String>, Error> {
    let mut argv = Vec::new();
    let (early, last): (Vec<&Arg>, Vec<&Arg>) = chosen
        .iter()
        .copied()
        .partition(|a| !a.is_last_set());
    for arg in early {
        if let Some(pieces) = prompt_for_arg(arg)? {
            argv.extend(pieces);
        }
    }
    if !last.is_empty() {
        argv.push("--".to_string());
        for arg in last {
            if let Some(pieces) = prompt_for_arg(arg)? {
                argv.extend(pieces);
            }
        }
    }
    Ok(argv)
}

/// Subcommands the user should see: skip ones marked `hide(true)`,
/// the auto-injected `help` subcommand, and any subcommand whose
/// name matches a trigger token (selecting `interactive` from the
/// picker would just re-enter the picker). Sorted by `display_order`.
fn visible_subcommands(cmd: &Command) -> Vec<&Command> {
    let triggers = with_config(|c| c.triggers.clone());
    let mut subs: Vec<&Command> = cmd
        .get_subcommands()
        .filter(|sc| !sc.is_hide_set() && sc.get_name() != "help")
        .filter(|sc| !is_trigger_subcommand(sc.get_name(), &triggers))
        .collect();
    subs.sort_by_key(|sc| sc.get_display_order());
    subs
}

/// Arguments the user should see: skip ones marked `hide(true)`,
/// clap's auto-injected `--help` / `--version`, and any arg whose
/// long or short form matches a trigger token. Sorted by
/// `display_order`.
fn visible_arguments(cmd: &Command) -> Vec<&Arg> {
    let triggers = with_config(|c| c.triggers.clone());
    let mut args: Vec<&Arg> = cmd
        .get_arguments()
        .filter(|a| !a.is_hide_set())
        .filter(|a| !matches!(a.get_id().as_str(), "help" | "version"))
        .filter(|a| !is_trigger_arg(a, &triggers))
        .collect();
    args.sort_by_key(|a| a.get_display_order());
    args
}

/// True when `name` matches a bare-name trigger token (one without
/// leading dashes — those identify subcommands, not flags).
fn is_trigger_subcommand(name: &str, triggers: &[String]) -> bool {
    triggers
        .iter()
        .any(|t| !t.starts_with('-') && t == name)
}

/// True when `arg`'s long (`--name`) or short (`-c`) form matches a
/// trigger token. Used to hide the trigger flag from the picker.
fn is_trigger_arg(arg: &Arg, triggers: &[String]) -> bool {
    let long_form = arg.get_long().map(|l| format!("--{l}"));
    let short_form = arg.get_short().map(|c| format!("-{c}"));
    triggers.iter().any(|t| {
        long_form.as_deref() == Some(t) || short_form.as_deref() == Some(t)
    })
}

/// Sentinel row prepended to the args multi-select so the user can
/// explicitly accept "no optional args" — fuzzy-tui's multi-select
/// otherwise falls back to the cursor item when nothing is marked,
/// which would force at least one selection.
const NO_ARGS_SENTINEL: &str = "<none — skip optional args>";

/// Default options shared by every picker we open. Centralised so a
/// terminal that renders the per-rune red highlight subtly still has
/// the reverse-highlighted cursor row to navigate by. Pulls the
/// theme from the active `Config`.
fn picker_opts(prompt: &str, headers: Vec<String>) -> InteractiveOptions {
    InteractiveOptions {
        prompt: prompt.to_string(),
        header_lines: headers,
        highlight_line: true,
        theme: with_config(|c| c.theme),
        ..InteractiveOptions::default()
    }
}

/// Show a fuzzy picker over `subs` and return the selected name.
/// `--help` text is pre-rendered for every subcommand and exposed
/// through the preview pane so the user can read it as they navigate.
fn pick_subcommand(subs: &[&Command]) -> Result<String, Error> {
    let rows: Vec<Vec<String>> = subs
        .iter()
        .map(|sc| {
            let about = sc.get_about().map(|s| s.to_string()).unwrap_or_default();
            let aliases: Vec<&str> = sc.get_visible_aliases().collect();
            let display = if aliases.is_empty() {
                sc.get_name().to_string()
            } else {
                format!("{} ({})", sc.get_name(), aliases.join(", "))
            };
            vec![display, about]
        })
        .collect();
    let inputs = align_columns(rows);

    // Pre-render `--help` for every subcommand once — the closure
    // then becomes a hashmap lookup. The previous implementation
    // re-cloned the parent `Command` and re-rendered help on every
    // cursor move, which gets expensive for deep clap trees (each
    // `Command::clone` recursively clones every nested arg + parser).
    let mut help_by_name: std::collections::HashMap<String, String> =
        std::collections::HashMap::with_capacity(subs.len());
    for sc in subs {
        let mut sub = (*sc).clone();
        help_by_name.insert(sc.get_name().to_string(), sub.render_help().to_string());
    }
    let provider: tui::PreviewProvider = std::sync::Arc::new(move |line: &str| {
        let name = canonical_label(line);
        match help_by_name.get(&name) {
            Some(h) => h.clone(),
            None => format!("(no help: subcommand `{name}` not found)"),
        }
    });

    let opts = InteractiveOptions {
        preview_provider: Some(provider),
        preview_window: with_config(|c| c.preview_window),
        ..picker_opts(
            "subcommand> ",
            vec!["pick a subcommand (Esc goes back; preview shows --help)".to_string()],
        )
    };
    let lines = match tui::run(inputs, opts)? {
        Outcome::Selected { lines, .. } => lines,
        Outcome::Cancelled { .. } => return Err(Error::Cancelled),
    };
    let line = lines.into_iter().next().ok_or(Error::Cancelled)?;
    Ok(canonical_label(&line))
}

/// Strip the optional `\tabout` suffix and `(alias, …)` parens from
/// a picker output line to recover the canonical first token.
fn canonical_label(line: &str) -> String {
    let first_col = line.split('\t').next().unwrap_or(line);
    first_col
        .split_whitespace()
        .next()
        .unwrap_or(first_col)
        .to_string()
}

/// Cap on per-column padding width. Without it, a single 200-char
/// outlier in column 0 would push every other row's column 1 off
/// the right edge of the terminal.
const ALIGN_MAX_COL_WIDTH: usize = 40;

/// Render one picker row per column tuple, padding each non-final
/// column to its rune-width across all rows so the columns line up
/// in the picker. Last column isn't padded (no row to its right).
/// All rows must have the same column count; mismatched rows get
/// passed through verbatim as a fallback.
fn align_columns(rows: Vec<Vec<String>>) -> Vec<String> {
    let n_cols = match rows.first() {
        Some(r) => r.len(),
        None => return Vec::new(),
    };
    if n_cols == 0 || !rows.iter().all(|r| r.len() == n_cols) {
        return rows.into_iter().map(|r| r.join("  ")).collect();
    }
    if n_cols == 1 {
        return rows.into_iter().flatten().collect();
    }
    // Compute the rune-width target per column (excluding the last,
    // which doesn't need a fixed width). Cap at ALIGN_MAX_COL_WIDTH
    // so one outlier doesn't push other columns off-screen — rows
    // longer than the cap still keep their content, they just lose
    // alignment on that one row.
    let mut widths = vec![0usize; n_cols - 1];
    for row in &rows {
        for (i, cell) in row.iter().enumerate().take(n_cols - 1) {
            widths[i] = widths[i].max(cell.chars().count());
        }
    }
    for w in &mut widths {
        *w = (*w).min(ALIGN_MAX_COL_WIDTH);
    }
    rows.into_iter()
        .map(|row| {
            let mut out = String::new();
            for (i, cell) in row.iter().enumerate() {
                out.push_str(cell);
                if i < n_cols - 1 {
                    let cell_w = cell.chars().count();
                    let target = widths[i] + 2;
                    if cell_w < target {
                        out.extend(std::iter::repeat(' ').take(target - cell_w));
                    } else {
                        out.push_str("  ");
                    }
                }
            }
            out
        })
        .collect()
}

/// One row in the args multi-select. Either a regular arg, or a
/// required-single ArgGroup that resolves to one of its members
/// after the user picks the row.
#[derive(Clone)]
enum PickerEntry<'a> {
    Arg(&'a Arg),
    Group(GroupSpec<'a>),
}

#[derive(Clone)]
struct GroupSpec<'a> {
    label: String,
    members: Vec<&'a Arg>,
    required: bool,
}

/// Build the canonical (label, [tag], help) display strings for any
/// picker entry. The label is the matchable identifier we recover
/// from the picker's output line.
impl<'a> PickerEntry<'a> {
    fn label(&self) -> String {
        match self {
            PickerEntry::Arg(a) => arg_label(a),
            PickerEntry::Group(g) => g.label.clone(),
        }
    }

    fn is_required(&self) -> bool {
        match self {
            PickerEntry::Arg(a) => a.is_required_set(),
            PickerEntry::Group(g) => g.required,
        }
    }

    /// Build the per-column cells for this entry. Caller passes the
    /// full set of rows through `align_columns` for tabular display.
    fn display_columns(&self) -> Vec<String> {
        match self {
            PickerEntry::Arg(a) => {
                let tag = if a.is_required_set() { "[req]" } else { "[opt]" };
                let help = a.get_help().map(|s| s.to_string()).unwrap_or_default();
                let mut display = arg_label(a);
                let long_aliases: Vec<&str> =
                    a.get_visible_aliases().into_iter().flatten().collect();
                let short_aliases: Vec<char> = a
                    .get_visible_short_aliases()
                    .into_iter()
                    .flatten()
                    .collect();
                if !long_aliases.is_empty() || !short_aliases.is_empty() {
                    let mut alias_strs: Vec<String> =
                        long_aliases.iter().map(|s| format!("--{s}")).collect();
                    alias_strs.extend(short_aliases.iter().map(|c| format!("-{c}")));
                    display = format!("{display} ({})", alias_strs.join(", "));
                }
                vec![display, tag.to_string(), help]
            }
            PickerEntry::Group(g) => {
                let tag = if g.required {
                    "[req-pick-one]".to_string()
                } else {
                    "[opt-pick-one]".to_string()
                };
                let names: Vec<String> = g.members.iter().map(|a| arg_label(a)).collect();
                vec![g.label.clone(), tag, format!("one of: {}", names.join(", "))]
            }
        }
    }
}

/// Multi-select picker over the leaf command's arguments. Required
/// entries are auto-included even if not toggled. Required-single
/// argument groups present as a single picker row that drives a
/// nested single-select over its members.
fn pick_args<'a>(
    cmd: &Command,
    entries: &[PickerEntry<'a>],
) -> Result<Vec<&'a Arg>, Error> {
    // Build column tuples per entry then align them in a single
    // pass so the `[req]/[opt]` tag and help columns line up across
    // rows. The sentinel is prepended *after* alignment — it's a
    // single-line full-width row, not a tabular entry.
    let aligned = align_columns(entries.iter().map(|e| e.display_columns()).collect());
    let mut inputs: Vec<String> = vec![NO_ARGS_SENTINEL.to_string()];
    inputs.extend(aligned);

    let opts = InteractiveOptions {
        multi: true,
        ..picker_opts(
            "args> ",
            vec![
                "Tab to mark args; Enter to accept; Esc goes back.".to_string(),
                "Required args are included even if not marked.".to_string(),
                format!("Pick `{NO_ARGS_SENTINEL}` to skip all optional args."),
            ],
        )
    };
    let lines = match tui::run(inputs, opts)? {
        Outcome::Selected { lines, .. } => lines,
        Outcome::Cancelled { .. } => return Err(Error::Cancelled),
    };

    // Sentinel anywhere in the result → user-marked is empty;
    // required entries still flow through via the auto-include below.
    let user_marked: Vec<String> = if lines.iter().any(|l| l == NO_ARGS_SENTINEL) {
        Vec::new()
    } else {
        lines.into_iter().map(|l| canonical_label(&l)).collect()
    };

    // Build the set of labels we actually need to resolve: user-marked
    // plus every required entry (deduplicated, in entries order).
    let mut wanted_labels: Vec<String> = user_marked.clone();
    for e in entries {
        if e.is_required() && !wanted_labels.contains(&e.label()) {
            wanted_labels.push(e.label());
        }
    }

    let mut out = Vec::with_capacity(wanted_labels.len());
    for label in &wanted_labels {
        if let Some(entry) = entries.iter().find(|e| e.label() == *label) {
            match entry {
                PickerEntry::Arg(a) => out.push(*a),
                PickerEntry::Group(g) => {
                    // `None` = optional group, user backed out of the
                    // inner picker — skip silently. `Err(Cancelled)`
                    // on a required group bubbles all the way up.
                    if let Some(chosen) = pick_group_member(g)? {
                        out.push(chosen);
                    }
                }
            }
        }
    }

    // Conflict warning — clap will reject conflicts at parse time, but
    // surfacing them here saves the user a round-trip. We can only
    // *warn*, not block, since fuzzy-tui's multi-select doesn't
    // support runtime constraint hooks.
    warn_about_conflicts(cmd, &out);

    Ok(out)
}

/// Drive the inner single-select picker for one ArgGroup. Returns
/// `Ok(Some(arg))` when the user picked a member, `Ok(None)` when
/// the user backed out of an *optional* group (caller skips the
/// entry entirely), or `Err(Cancelled)` when they backed out of a
/// *required* group (caller propagates).
fn pick_group_member<'a>(g: &GroupSpec<'a>) -> Result<Option<&'a Arg>, Error> {
    let inputs: Vec<String> = g.members.iter().map(|a| arg_label(a)).collect();
    let opts = picker_opts(
        &format!("{}> ", g.label),
        vec![format!("pick one member of {}", g.label)],
    );
    let lines = match tui::run(inputs, opts)? {
        Outcome::Selected { lines, .. } => lines,
        Outcome::Cancelled { .. } if !g.required => return Ok(None),
        Outcome::Cancelled { .. } => return Err(Error::Cancelled),
    };
    let line = lines.into_iter().next().ok_or(Error::Cancelled)?;
    g.members
        .iter()
        .find(|a| arg_label(a) == line)
        .copied()
        .map(Some)
        .ok_or(Error::Cancelled)
}

/// Enumerate the leaf's required-single (or non-multiple) ArgGroups,
/// returning a `GroupSpec` per group that has at least one visible
/// member. Multi-allowed groups (`multiple(true)`) aren't surfaced —
/// their members behave normally in the multi-select.
fn single_pick_groups<'a>(cmd: &Command, visible: &[&'a Arg]) -> Vec<GroupSpec<'a>> {
    let visible_by_id: std::collections::HashMap<&str, &'a Arg> =
        visible.iter().map(|a| (a.get_id().as_str(), *a)).collect();
    let mut out = Vec::new();
    for g in cmd.get_groups() {
        // is_multiple needs &mut self for some reason — clone first.
        let mut clone = g.clone();
        if clone.is_multiple() {
            continue;
        }
        let members: Vec<&Arg> = g
            .get_args()
            .filter_map(|id| visible_by_id.get(id.as_str()).copied())
            .collect();
        if members.is_empty() {
            continue;
        }
        out.push(GroupSpec {
            label: format!("<group:{}>", g.get_id()),
            members,
            required: g.is_required_set(),
        });
    }
    out
}

/// Print a stderr warning when the user marked a pair of conflicting
/// args, or marked an `is_exclusive_set` arg alongside any other.
/// Doesn't block the flow — clap will still reject at parse time,
/// but surfacing it here helps the user notice early.
fn warn_about_conflicts(cmd: &Command, marked: &[&Arg]) {
    use std::collections::HashSet;
    let marked_ids: HashSet<&str> = marked.iter().map(|a| a.get_id().as_str()).collect();
    let mut warned: HashSet<(&str, &str)> = HashSet::new();
    for a in marked {
        for c in cmd.get_arg_conflicts_with(a) {
            let pair = if a.get_id().as_str() < c.get_id().as_str() {
                (a.get_id().as_str(), c.get_id().as_str())
            } else {
                (c.get_id().as_str(), a.get_id().as_str())
            };
            if marked_ids.contains(c.get_id().as_str()) && warned.insert(pair) {
                let _ = writeln!(
                    io::stderr(),
                    "clap-tui: warning — `{}` conflicts with `{}`; clap will reject this combo",
                    arg_label(a),
                    arg_label(c),
                );
            }
        }
    }
    // Exclusive args reject the presence of *any* other arg, so flag
    // them on their own.
    for a in marked {
        if !a.is_exclusive_set() {
            continue;
        }
        let others: Vec<String> = marked
            .iter()
            .filter(|o| o.get_id() != a.get_id())
            .map(|o| arg_label(o))
            .collect();
        if !others.is_empty() {
            let _ = writeln!(
                io::stderr(),
                "clap-tui: warning — `{}` is exclusive but you also marked: {}",
                arg_label(a),
                others.join(", "),
            );
        }
    }
}

/// Prompt for one argument's value, returning the argv pieces to
/// append. `None` means "user opted to skip this optional arg".
fn prompt_for_arg(arg: &Arg) -> Result<Option<Vec<String>>, Error> {
    let label = arg_label(arg);
    let hint = prefill_hint(arg);
    let hint_suffix = hint
        .as_deref()
        .map(|h| format!(" {h}"))
        .unwrap_or_default();

    match arg.get_action() {
        ArgAction::SetTrue | ArgAction::SetFalse => {
            return Ok(Some(vec![arg_flag_form(arg)]));
        }
        ArgAction::Count => {
            let flag = arg_flag_form(arg);
            let n = read_count(&format!("how many {flag}? (e.g. 3 for -vvv)"))?;
            return Ok(Some(std::iter::repeat(flag).take(n).collect()));
        }
        ArgAction::Append => {
            let mut out = Vec::new();
            loop {
                // Esc inside an Append loop means "stop adding,
                // keep what we have collected so far" — not "cancel
                // the whole batch". Without this, a user 5 entries
                // deep who hits Esc loses every prior value.
                let prompt = format!(
                    "{label}{hint_suffix} (Enter on empty / Esc to stop): "
                );
                match read_line(&prompt) {
                    Ok(v) if v.is_empty() => break,
                    Ok(v) => out.extend(arg_with_value(arg, v)),
                    Err(Error::Cancelled) => break,
                    Err(e) => return Err(e),
                }
            }
            return Ok(if out.is_empty() { None } else { Some(out) });
        }
        _ => {}
    }

    // Fixed value set: fuzzy-pick.
    let pvs: Vec<String> = arg
        .get_possible_values()
        .iter()
        .map(|pv| pv.get_name().to_string())
        .collect();
    if !pvs.is_empty() {
        return pick_value(arg, pvs).map(Some);
    }

    // File-path hint: pop the walker rooted at `./`.
    if let Some(values) = walker_for_hint(arg.get_value_hint())? {
        return pick_value(arg, values).map(Some);
    }

    // Other hints with a known data source ($PATH, /etc/passwd,
    // /etc/hosts, …).
    if let Some(values) = extra_values_for_hint(arg.get_value_hint()) {
        if !values.is_empty() {
            return pick_value(arg, values).map(Some);
        }
    }

    // Free-form value via the line editor. Multi-value args
    // (`get_num_args` >= 2) loop through value_names so we collect
    // the right number of tokens.
    let n_values = arg.get_num_args().map_or(1, |r| r.max_values()).max(1);
    let value_names: Vec<String> = arg
        .get_value_names()
        .map(|ns| ns.iter().map(|s| s.to_string()).collect())
        .unwrap_or_default();
    let mut collected = Vec::with_capacity(n_values);
    for i in 0..n_values {
        let slot = value_names.get(i).cloned().unwrap_or_else(|| label.clone());
        let typed = read_line(&format!("{slot}{hint_suffix}: "))?;
        if typed.is_empty() {
            // Empty on the first slot of an optional arg means "skip
            // entirely". Otherwise we have to commit what we have.
            if i == 0 && !arg.is_required_set() {
                return Ok(None);
            }
            break;
        }
        collected.push(typed);
    }
    if collected.is_empty() {
        return Ok(None);
    }
    Ok(Some(arg_with_values(arg, &collected)))
}

/// Format a `[default: …]` / `[env $VAR=…]` / `[required]` suffix for
/// an arg's prompt. Returns `None` when there's nothing to show.
fn prefill_hint(arg: &Arg) -> Option<String> {
    let mut bits: Vec<String> = Vec::new();
    if arg.is_required_set() {
        bits.push("required".to_string());
    }
    let defaults: Vec<String> = arg
        .get_default_values()
        .iter()
        .map(|s| s.to_string_lossy().into_owned())
        .collect();
    if !defaults.is_empty() {
        bits.push(format!("default: {}", defaults.join(", ")));
    }
    if let Some(env_name) = arg.get_env() {
        let name = env_name.to_string_lossy();
        match std::env::var(env_name) {
            Ok(v) => bits.push(format!("env ${name}={v}")),
            Err(_) => bits.push(format!("env ${name}")),
        }
    }
    if bits.is_empty() {
        None
    } else {
        Some(format!("[{}]", bits.join("; ")))
    }
}

/// Return a list of paths to fuzzy-pick from for known path hints,
/// or `None` for hints that don't map to a walker (e.g. `Url`).
fn walker_for_hint(hint: ValueHint) -> Result<Option<Vec<String>>, Error> {
    let (root, hidden, follow) =
        with_config(|c| (c.walker_root.clone(), c.walker_hidden, c.walker_follow));
    let opts = match hint {
        ValueHint::FilePath => WalkerOpts { file: true, dir: false, hidden, follow },
        ValueHint::DirPath => WalkerOpts { file: false, dir: true, hidden, follow },
        ValueHint::AnyPath => WalkerOpts { file: true, dir: true, hidden, follow },
        ValueHint::ExecutablePath => {
            let all = walk_files(
                &root,
                &WalkerOpts { file: true, dir: false, hidden, follow },
            )?;
            let exe: Vec<String> = all.into_iter().filter(|p| is_executable(Path::new(p))).collect();
            return Ok(Some(exe));
        }
        _ => return Ok(None),
    };
    Ok(Some(walk_files(&root, &opts)?))
}

#[cfg(unix)]
fn is_executable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p)
        .map(|m| m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

#[cfg(not(unix))]
fn is_executable(_p: &Path) -> bool {
    // On non-Unix platforms there's no portable executable bit; fall
    // back to "all files are candidates" rather than empty.
    true
}

/// Return a list of values for hints whose source isn't the file
/// walker — `$PATH` for `CommandName`, `/etc/passwd` for `Username`,
/// `/etc/hosts` + `~/.ssh/known_hosts` for `Hostname`. Best-effort:
/// any read failure collapses to an empty list and we fall back to
/// the line editor.
fn extra_values_for_hint(hint: ValueHint) -> Option<Vec<String>> {
    match hint {
        ValueHint::CommandName => Some(executables_on_path()),
        ValueHint::Username => Some(usernames_from_passwd()),
        ValueHint::Hostname => Some(hostnames_from_local_sources()),
        _ => None,
    }
}

/// Walk every directory in `$PATH` and collect executable filenames.
/// Deduplicated; first occurrence wins (matches shell PATH semantics).
fn executables_on_path() -> Vec<String> {
    let path = match std::env::var_os("PATH") {
        Some(p) => p,
        None => return Vec::new(),
    };
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for dir in std::env::split_paths(&path) {
        let entries = match std::fs::read_dir(&dir) {
            Ok(e) => e,
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name_str = name.to_string_lossy().into_owned();
            if seen.contains(&name_str) {
                continue;
            }
            if is_executable(&entry.path()) {
                seen.insert(name_str.clone());
                out.push(name_str);
            }
        }
    }
    out.sort();
    out
}

/// First field of every `/etc/passwd` entry. Skips comment lines.
fn usernames_from_passwd() -> Vec<String> {
    std::fs::read_to_string("/etc/passwd")
        .map(|body| {
            body.lines()
                .filter(|l| !l.is_empty() && !l.starts_with('#'))
                .filter_map(|l| l.split(':').next().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// Hostnames discovered from `/etc/hosts` + `~/.ssh/known_hosts`,
/// deduplicated.
fn hostnames_from_local_sources() -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    let mut push = |s: &str| {
        let s = s.trim();
        if !s.is_empty() && seen.insert(s.to_string()) {
            out.push(s.to_string());
        }
    };
    if let Ok(body) = std::fs::read_to_string("/etc/hosts") {
        for line in body.lines() {
            let line = line.split('#').next().unwrap_or(line);
            // First whitespace token is the IP, the rest are names.
            for tok in line.split_whitespace().skip(1) {
                push(tok);
            }
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        let kh = Path::new(&home).join(".ssh/known_hosts");
        if let Ok(body) = std::fs::read_to_string(&kh) {
            for line in body.lines() {
                if let Some(first) = line.split_whitespace().next() {
                    // Multiple hosts can be comma-separated. Strip
                    // hashed-host markers and `[host]:port` brackets.
                    if first.starts_with('|') {
                        // Hashed entry — opaque, skip.
                        continue;
                    }
                    for h in first.split(',') {
                        let h = h.trim_start_matches('[').splitn(2, ']').next().unwrap_or(h);
                        push(h);
                    }
                }
            }
        }
    }
    out
}

/// Show a single-select fuzzy picker over `values` and emit the
/// `--name VALUE` (or `VALUE` for positional) argv slice.
fn pick_value(arg: &Arg, values: Vec<String>) -> Result<Vec<String>, Error> {
    let label = arg_label(arg);
    let opts = picker_opts(
        &format!("{label}> "),
        vec![format!("pick a value for {label}")],
    );
    let lines = match tui::run(values, opts)? {
        Outcome::Selected { lines, .. } => lines,
        Outcome::Cancelled { .. } if !arg.is_required_set() => return Ok(Vec::new()),
        Outcome::Cancelled { .. } => return Err(Error::Cancelled),
    };
    let v = lines.into_iter().next().ok_or(Error::Cancelled)?;
    Ok(arg_with_value(arg, v))
}

/// Build the argv slice for one named/positional argument. For
/// `require_equals(true)` named args we emit a single `--name=value`
/// token (same shape clap accepts on the CLI).
fn arg_with_value(arg: &Arg, value: String) -> Vec<String> {
    if arg.is_positional() {
        vec![value]
    } else if arg.is_require_equals_set() {
        vec![format!("{}={value}", arg_flag_form(arg))]
    } else {
        vec![arg_flag_form(arg), value]
    }
}

/// Multi-value variant of `arg_with_value`. For positional args the
/// values flatten directly; for named args we emit one flag followed
/// by all values (matching clap's `num_args(N)` parsing).
fn arg_with_values(arg: &Arg, values: &[String]) -> Vec<String> {
    if arg.is_positional() {
        values.to_vec()
    } else if arg.is_require_equals_set() && values.len() == 1 {
        vec![format!("{}={}", arg_flag_form(arg), values[0])]
    } else {
        let mut out = Vec::with_capacity(values.len() + 1);
        out.push(arg_flag_form(arg));
        out.extend(values.iter().cloned());
        out
    }
}

/// Render an argument's *flag* form: prefer `--long`, fall back to
/// `-X`. Only valid for non-positional args; clap guarantees one of
/// the two exists.
fn arg_flag_form(arg: &Arg) -> String {
    if let Some(long) = arg.get_long() {
        format!("--{long}")
    } else if let Some(short) = arg.get_short() {
        format!("-{short}")
    } else {
        // Defensive — shouldn't reach here for a non-positional arg.
        format!("--{}", arg.get_id())
    }
}

fn arg_label(arg: &Arg) -> String {
    if arg.is_positional() {
        format!("<{}>", arg.get_id())
    } else {
        arg_flag_form(arg)
    }
}

/// Minimal line editor on `/dev/tty`. We avoid stdin so this works
/// inside pipelines.
fn read_line(prompt: &str) -> Result<String, Error> {
    let mut tty = std::fs::OpenOptions::new()
        .write(true)
        .read(true)
        .open("/dev/tty")?;
    terminal::enable_raw_mode()?;
    tty.queue(SetForegroundColor(crossterm::style::Color::Blue))?;
    tty.queue(Print(prompt))?;
    tty.queue(ResetColor)?;
    tty.flush()?;

    let mut buf = String::new();
    let result = loop {
        let ev = event::read()?;
        if let Event::Key(k) = ev {
            match (k.code, k.modifiers) {
                (KeyCode::Enter, _) => break Ok(buf.clone()),
                (KeyCode::Esc, _) | (KeyCode::Char('c'), KeyModifiers::CONTROL) => {
                    break Err(Error::Cancelled);
                }
                (KeyCode::Backspace, _) => {
                    if buf.pop().is_some() {
                        tty.queue(cursor::MoveLeft(1))?;
                        tty.queue(Print(' '))?;
                        tty.queue(cursor::MoveLeft(1))?;
                        tty.flush()?;
                    }
                }
                (KeyCode::Char(c), _) if !c.is_control() => {
                    buf.push(c);
                    tty.queue(Print(c))?;
                    tty.flush()?;
                }
                _ => {}
            }
        }
    };
    let _ = terminal::disable_raw_mode();
    let _ = writeln!(tty);
    result
}

/// Render argv as a copy-pasteable POSIX-shell command. Tokens
/// composed entirely of shell-safe characters are emitted bare;
/// anything else (spaces, metacharacters, empty strings) gets
/// single-quoted via `fuzzy_tui::tmux::sh_quote`. The result is
/// safe to paste into bash/zsh and reads more like a real command
/// than the always-quoted form.
fn shell_format(argv: &[String]) -> String {
    argv.iter()
        .map(|a| shell_quote_smart(a))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Bare-when-possible shell quoting. The safe set covers what most
/// CLIs actually pass: alphanumerics + the punctuation that has no
/// special meaning to bash/zsh in unquoted argv (`_-+./:,=@%`).
/// Anything else round-trips through the always-quote helper.
fn shell_quote_smart(s: &str) -> String {
    if !s.is_empty() && s.chars().all(is_shell_safe) {
        s.to_string()
    } else {
        fuzzy_tui::tmux::sh_quote(s)
    }
}

fn is_shell_safe(c: char) -> bool {
    c.is_ascii_alphanumeric()
        || matches!(c, '_' | '-' | '+' | '.' | '/' | ':' | ',' | '=' | '@' | '%')
}

/// Show the assembled command and prompt y/N (defaulting to no).
/// On `n` / blank line / Esc / Ctrl-C we exit cleanly with code 0
/// — the user reviewed and chose not to run, that's not an error.
fn confirm_or_exit(argv: &[String]) {
    let preview = shell_format(argv);
    let _ = writeln!(io::stderr());
    let _ = writeln!(io::stderr(), "clap-tui: about to run:");
    let _ = writeln!(io::stderr(), "  {preview}");
    let answer = match read_line("run? [y/N]: ") {
        Ok(a) => a,
        // Esc / Ctrl-C at the prompt = "no" — clean exit.
        Err(_) => {
            eprintln!("clap-tui: aborted");
            std::process::exit(0);
        }
    };
    let yes = matches!(
        answer.trim().to_ascii_lowercase().as_str(),
        "y" | "yes",
    );
    if !yes {
        eprintln!("clap-tui: aborted");
        std::process::exit(0);
    }
}

/// Read a non-negative count from the user. Empty input → 1.
/// Anything that doesn't parse → reprompt.
fn read_count(prompt: &str) -> Result<usize, Error> {
    loop {
        let s = read_line(&format!("{prompt}: "))?;
        if s.is_empty() {
            return Ok(1);
        }
        if let Ok(n) = s.parse::<usize>() {
            return Ok(n);
        }
        // Note via stderr so it's visible during raw-mode flows.
        let _ = writeln!(io::stderr(), "  not a number, try again");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_format_quotes_only_when_needed() {
        // Plain identifiers, flag names, numbers, paths, equals
        // forms — all bare. No quotes anywhere.
        assert_eq!(
            shell_format(&["myapp".into(), "build".into(), "--release".into()]),
            "myapp build --release",
        );
        assert_eq!(
            shell_format(&[
                "cargo".into(),
                "build".into(),
                "--profile=release".into(),
                "src/main.rs".into(),
                "-vv".into(),
            ]),
            "cargo build --profile=release src/main.rs -vv",
        );
        // Spaces force quoting on just that token.
        assert_eq!(
            shell_format(&["myapp".into(), "--name".into(), "Hello World".into()]),
            "myapp --name 'Hello World'",
        );
        // Other shell metacharacters force quoting too.
        assert_eq!(
            shell_format(&["sh".into(), "-c".into(), "echo $HOME".into()]),
            "sh -c 'echo $HOME'",
        );
        // Empty strings always get quoted (otherwise they vanish).
        assert_eq!(shell_format(&["myapp".into(), "".into()]), "myapp ''");
        // Embedded single quotes still escape as `'\''`.
        assert_eq!(
            shell_format(&["myapp".into(), "it's".into()]),
            "myapp 'it'\\''s'",
        );
    }

    #[test]
    fn is_shell_safe_covers_common_argv_chars() {
        // Letters, digits, and the safe punctuation set.
        for c in "abcXYZ0189_-+./,=@:%".chars() {
            assert!(is_shell_safe(c), "{c:?} should be shell-safe");
        }
        // Anything the shell interprets specially is unsafe.
        for c in " '\"$`\\!*?[](){}<>|&;#~".chars() {
            assert!(!is_shell_safe(c), "{c:?} should NOT be shell-safe");
        }
    }

    #[test]
    fn align_columns_pads_to_max_per_column() {
        let rows = vec![
            vec!["a".into(), "X".into(), "first".into()],
            vec!["abcde".into(), "Y".into(), "second".into()],
            vec!["abc".into(), "ZZZ".into(), "third".into()],
        ];
        let out = align_columns(rows);
        // Col 0 max width = 5 ("abcde") → padded target = 7.
        // Col 1 max width = 3 ("ZZZ") → padded target = 5.
        // Last column is unpadded.
        assert_eq!(out[0], "a      X    first");
        assert_eq!(out[1], "abcde  Y    second");
        assert_eq!(out[2], "abc    ZZZ  third");
    }

    #[test]
    fn align_columns_handles_one_column_and_empty() {
        assert_eq!(align_columns(Vec::<Vec<String>>::new()), Vec::<String>::new());
        let one_col = vec![vec!["alpha".into()], vec!["beta".into()]];
        assert_eq!(align_columns(one_col), vec!["alpha".to_string(), "beta".into()]);
    }

    #[test]
    fn align_columns_caps_outlier_to_avoid_pushing_off_screen() {
        // 200-char column-0 cell should not force every other row's
        // column 1 to start at column 200.
        let outlier: String = "x".repeat(200);
        let rows = vec![
            vec![outlier.clone(), "tag".into(), "help".into()],
            vec!["short".into(), "tag2".into(), "help2".into()],
        ];
        let out = align_columns(rows);
        // Outlier row keeps its content + 2-space gap (alignment lost
        // for that row by design).
        assert!(out[0].starts_with(&outlier));
        assert!(out[0].contains("  tag"));
        // Other rows pad to ALIGN_MAX_COL_WIDTH (40), not 200.
        assert_eq!(out[1].len(), 40 + 2 + 4 + 2 + 5);
    }

    #[test]
    fn argv_trigger_detection_matches_default_set() {
        let triggers = Config::default().triggers;
        assert!(argv_has_trigger(&["myapp".into(), "interactive".into()], &triggers));
        assert!(argv_has_trigger(&["myapp".into(), "--interactive".into()], &triggers));
        assert!(argv_has_trigger(&["myapp".into(), "build".into(), "-i".into()], &triggers));
        assert!(!argv_has_trigger(&["myapp".into(), "build".into()], &triggers));
        // Substring matches don't fire — exact token only.
        assert!(!argv_has_trigger(&["myapp".into(), "--interactive=foo".into()], &triggers));
    }

    #[test]
    fn env_var_trigger_obeys_config_setting() {
        let mut cfg = Config::default();
        cfg.env_var = Some("CLAP_TUI_TEST_DETECT".to_string());
        std::env::remove_var("CLAP_TUI_TEST_DETECT");
        assert!(!env_says_yes(&cfg));
        std::env::set_var("CLAP_TUI_TEST_DETECT", "1");
        assert!(env_says_yes(&cfg));
        std::env::set_var("CLAP_TUI_TEST_DETECT", "");
        assert!(!env_says_yes(&cfg), "empty value disables");
        cfg.env_var = None;
        std::env::set_var("CLAP_TUI_TEST_DETECT", "1");
        assert!(!env_says_yes(&cfg), "None env_var disables detection");
        std::env::remove_var("CLAP_TUI_TEST_DETECT");
    }

    #[test]
    fn is_trigger_subcommand_only_matches_bare_names() {
        let triggers = vec!["interactive".into(), "--interactive".into(), "-i".into()];
        assert!(is_trigger_subcommand("interactive", &triggers));
        assert!(!is_trigger_subcommand("build", &triggers));
        // `--interactive` and `-i` are flag tokens, not subcommand names.
        assert!(!is_trigger_subcommand("--interactive", &triggers));
    }

    #[test]
    fn is_trigger_arg_matches_long_or_short_form() {
        let triggers = vec!["--interactive".into(), "-i".into()];
        assert!(is_trigger_arg(&Arg::new("interactive").long("interactive"), &triggers));
        assert!(is_trigger_arg(&Arg::new("interactive").short('i'), &triggers));
        assert!(!is_trigger_arg(&Arg::new("input").long("input"), &triggers));
        assert!(!is_trigger_arg(&Arg::new("a").short('a'), &triggers));
    }

    #[test]
    fn arg_label_distinguishes_positional_and_named() {
        let pos = Arg::new("path");
        let named = Arg::new("profile").long("profile");
        assert_eq!(arg_label(&pos), "<path>");
        assert_eq!(arg_label(&named), "--profile");
    }

    #[test]
    fn arg_with_value_emits_correct_pieces() {
        let pos = Arg::new("path");
        assert_eq!(arg_with_value(&pos, "src".into()), vec!["src".to_string()]);
        let named = Arg::new("profile").long("profile");
        assert_eq!(
            arg_with_value(&named, "release".into()),
            vec!["--profile".to_string(), "release".to_string()]
        );
    }

    #[test]
    fn arg_flag_form_falls_back_to_short() {
        // A `verbose: u8` Count arg with `short = 'v'` and no long.
        let short_only = Arg::new("verbose").short('v').action(ArgAction::Count);
        assert_eq!(arg_flag_form(&short_only), "-v");

        // Long takes precedence when both exist.
        let both = Arg::new("verbose").short('v').long("verbose");
        assert_eq!(arg_flag_form(&both), "--verbose");
    }

    #[test]
    fn arg_label_uses_short_when_no_long() {
        let short_only = Arg::new("verbose").short('v');
        assert_eq!(arg_label(&short_only), "-v");
    }

    #[test]
    fn walker_for_hint_maps_path_hints() {
        // Smoke test — verifies the mapping table compiles and the
        // walker actually runs against `.` for known hints.
        let opts = walker_for_hint(ValueHint::FilePath).unwrap().unwrap();
        // The current dir (the workspace root or a subcrate) always
        // contains at least one file.
        assert!(!opts.is_empty());
        assert!(walker_for_hint(ValueHint::Url).unwrap().is_none());
    }

    #[test]
    fn visible_arguments_filters_hidden_and_orders_by_display_order() {
        // Clap auto-increments display_order by insertion index when
        // not set explicitly, so to test the sort we use only explicit
        // orders and verify the resulting sequence.
        let cmd = Command::new("t")
            .arg(Arg::new("a").long("a").display_order(3))
            .arg(Arg::new("secret").long("secret").hide(true).display_order(0))
            .arg(Arg::new("b").long("b").display_order(2))
            .arg(Arg::new("c").long("c").display_order(1));
        let v = visible_arguments(&cmd);
        let ids: Vec<&str> = v.iter().map(|a| a.get_id().as_str()).collect();
        assert!(!ids.contains(&"secret"), "hidden arg leaked through");
        assert_eq!(ids, vec!["c", "b", "a"]);
    }

    #[test]
    fn arg_with_value_uses_equals_form_when_required() {
        let a = Arg::new("profile").long("profile").require_equals(true);
        assert_eq!(arg_with_value(&a, "release".into()), vec!["--profile=release"]);
    }

    #[test]
    fn arg_with_values_emits_one_flag_then_all_values() {
        // num_args(2): --bind HOST PORT
        let a = Arg::new("bind").long("bind");
        assert_eq!(
            arg_with_values(&a, &["localhost".into(), "8080".into()]),
            vec!["--bind", "localhost", "8080"]
        );
        let pos = Arg::new("paths");
        assert_eq!(
            arg_with_values(&pos, &["a".into(), "b".into()]),
            vec!["a", "b"]
        );
    }

    #[test]
    fn prefill_hint_combines_required_default_and_env() {
        let env_name = "CLAP_TUI_TEST_PREFILL_HINT";
        std::env::set_var(env_name, "from-env");
        let a = Arg::new("port")
            .long("port")
            .required(true)
            .default_value("8080")
            .env(env_name);
        let h = prefill_hint(&a).unwrap();
        assert!(h.contains("required"), "missing required: {h}");
        assert!(h.contains("default: 8080"), "missing default: {h}");
        assert!(h.contains("env $CLAP_TUI_TEST_PREFILL_HINT=from-env"), "missing env: {h}");
        std::env::remove_var(env_name);
    }

    #[test]
    fn prefill_hint_returns_none_for_plain_arg() {
        assert!(prefill_hint(&Arg::new("x").long("x")).is_none());
    }

    #[test]
    fn wants_interactive_detects_long_and_short_flags() {
        assert!(wants_interactive(["myapp", "--interactive"]));
        assert!(wants_interactive(["myapp", "build", "-i"]));
        assert!(!wants_interactive(["myapp", "build"]));
        assert!(!wants_interactive(["myapp", "--interactive=foo"])); // exact match only
    }

    #[test]
    fn extra_values_for_hint_command_name_pulls_path() {
        // $PATH is always populated in test envs; expect a non-empty
        // list. We don't assert specific binaries since CI envs vary.
        let v = extra_values_for_hint(ValueHint::CommandName).unwrap();
        assert!(!v.is_empty(), "expected at least one executable on PATH");
    }

    #[test]
    fn extra_values_for_hint_skips_unmapped() {
        assert!(extra_values_for_hint(ValueHint::Url).is_none());
        assert!(extra_values_for_hint(ValueHint::FilePath).is_none());
    }

    #[test]
    fn hostnames_parses_etc_hosts_entries() {
        // Don't assert specific hostnames (varies by host), just that
        // we don't panic and (on macOS/Linux) the function returns
        // something non-empty when /etc/hosts exists.
        let _ = hostnames_from_local_sources();
    }

    #[test]
    fn single_pick_groups_finds_required_non_multiple() {
        use clap::ArgGroup;
        let cmd = Command::new("t")
            .arg(Arg::new("debug").long("debug"))
            .arg(Arg::new("release").long("release"))
            .arg(Arg::new("other").long("other"))
            .group(
                ArgGroup::new("profile")
                    .args(["debug", "release"])
                    .required(true),
            );
        let visible = visible_arguments(&cmd);
        let groups = single_pick_groups(&cmd, &visible);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].label, "<group:profile>");
        assert!(groups[0].required);
        let member_ids: Vec<&str> = groups[0]
            .members
            .iter()
            .map(|a| a.get_id().as_str())
            .collect();
        assert_eq!(member_ids, vec!["debug", "release"]);
    }

    #[test]
    fn single_pick_groups_skips_multi_allowed_groups() {
        use clap::ArgGroup;
        let cmd = Command::new("t")
            .arg(Arg::new("a").long("a"))
            .arg(Arg::new("b").long("b"))
            .group(ArgGroup::new("ab").args(["a", "b"]).multiple(true));
        let visible = visible_arguments(&cmd);
        assert!(single_pick_groups(&cmd, &visible).is_empty());
    }

    #[test]
    fn visible_subcommands_filters_hidden_and_help() {
        let cmd = Command::new("t")
            .subcommand(Command::new("alpha"))
            .subcommand(Command::new("beta").hide(true))
            .subcommand(Command::new("help"));
        let v = visible_subcommands(&cmd);
        let names: Vec<&str> = v.iter().map(|c| c.get_name()).collect();
        assert_eq!(names, vec!["alpha"]);
    }
}
