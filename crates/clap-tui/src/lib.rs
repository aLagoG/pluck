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

use clap::{Arg, ArgAction, Command, ValueHint};
use crossterm::{
    cursor,
    event::{self, Event, KeyCode, KeyModifiers},
    style::{Print, ResetColor, SetForegroundColor},
    terminal,
    QueueableCommand,
};
use fuzzy_tui::input::{walk_files, WalkerOpts};
use fuzzy_tui::tui::{self, InteractiveOptions, Outcome};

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

/// Drive the interactive flow against `cmd` and return the resulting
/// argv (program name first, ready to pass to `get_matches_from`).
pub fn run(cmd: Command) -> Result<Vec<String>, Error> {
    let program = cmd.get_name().to_string();
    let mut argv: Vec<String> = vec![program];

    // Walk the command tree, picking nested subcommands as we go.
    let mut current = cmd;
    loop {
        let subs: Vec<&Command> = visible_subcommands(&current);
        if subs.is_empty() {
            break;
        }
        let picked = pick_subcommand(&subs)?;
        argv.push(picked.to_string());
        let next = current
            .find_subcommand(&picked)
            .expect("picker only returns names from get_subcommands")
            .clone();
        current = next;
    }

    // Multi-select which args to provide; required ones auto-include.
    let visible_args = visible_arguments(&current);
    let to_prompt = if visible_args.is_empty() {
        Vec::new()
    } else {
        pick_args(&visible_args)?
    };

    for arg in to_prompt {
        if let Some(pieces) = prompt_for_arg(arg)? {
            argv.extend(pieces);
        }
    }
    Ok(argv)
}

/// Subcommands the user should see: skip ones marked `hide(true)`
/// and the auto-injected `help` subcommand. Sorted by `display_order`.
fn visible_subcommands(cmd: &Command) -> Vec<&Command> {
    let mut subs: Vec<&Command> = cmd
        .get_subcommands()
        .filter(|sc| !sc.is_hide_set() && sc.get_name() != "help")
        .collect();
    subs.sort_by_key(|sc| sc.get_display_order());
    subs
}

/// Arguments the user should see: skip ones marked `hide(true)` and
/// clap's auto-injected `--help` / `--version`. Sorted by
/// `display_order`.
fn visible_arguments(cmd: &Command) -> Vec<&Arg> {
    let mut args: Vec<&Arg> = cmd
        .get_arguments()
        .filter(|a| !a.is_hide_set())
        .filter(|a| !matches!(a.get_id().as_str(), "help" | "version"))
        .collect();
    args.sort_by_key(|a| a.get_display_order());
    args
}

/// Sentinel row prepended to the args multi-select so the user can
/// explicitly accept "no optional args" — fuzzy-tui's multi-select
/// otherwise falls back to the cursor item when nothing is marked,
/// which would force at least one selection.
const NO_ARGS_SENTINEL: &str = "<none — skip optional args>";

/// Default options shared by every picker we open. Centralised so a
/// terminal that renders the per-rune red highlight subtly still has
/// the reverse-highlighted cursor row to navigate by.
fn picker_opts(prompt: &str, headers: Vec<String>) -> InteractiveOptions {
    InteractiveOptions {
        prompt: prompt.to_string(),
        header_lines: headers,
        highlight_line: true,
        ..InteractiveOptions::default()
    }
}

/// Show a fuzzy picker over `subs` and return the selected name.
fn pick_subcommand(subs: &[&Command]) -> Result<String, Error> {
    let inputs: Vec<String> = subs
        .iter()
        .map(|sc| {
            let about = sc.get_about().map(|s| s.to_string()).unwrap_or_default();
            // Fold visible aliases into the matchable text so typing
            // an alias still finds the command. Display layout:
            // `name (alias1, alias2)\tabout`
            let aliases: Vec<&str> = sc.get_visible_aliases().collect();
            let display = if aliases.is_empty() {
                sc.get_name().to_string()
            } else {
                format!("{} ({})", sc.get_name(), aliases.join(", "))
            };
            format!("{display}\t{about}")
        })
        .collect();

    let opts = picker_opts(
        "subcommand> ",
        vec!["pick a subcommand (Esc cancels)".to_string()],
    );
    let lines = match tui::run(inputs, opts)? {
        Outcome::Selected { lines, .. } => lines,
        Outcome::Cancelled { .. } => return Err(Error::Cancelled),
    };
    let line = lines.into_iter().next().ok_or(Error::Cancelled)?;
    // First column may be `name (alias1, alias2)` — strip the parens
    // suffix to recover the canonical name.
    let first_col = line.split('\t').next().unwrap_or(&line);
    let name = first_col
        .split_whitespace()
        .next()
        .unwrap_or(first_col)
        .to_string();
    Ok(name)
}

/// Multi-select picker over the leaf command's arguments. Required
/// args are auto-included even if the user didn't toggle them.
/// Returns the args to prompt, in the order they should be asked.
fn pick_args<'a>(args: &[&'a Arg]) -> Result<Vec<&'a Arg>, Error> {
    // `name<TAB>[req]/[opt]<TAB>help` — three-column display so
    // matching aligns and required args stand out. The sentinel row
    // gives the user a way to accept "no optional args" (otherwise
    // fuzzy-tui's multi-select returns the cursor item when nothing
    // is marked, forcing a selection).
    let mut inputs: Vec<String> = vec![NO_ARGS_SENTINEL.to_string()];
    inputs.extend(args.iter().map(|a| {
        let tag = if a.is_required_set() { "[req]" } else { "[opt]" };
        let help = a.get_help().map(|s| s.to_string()).unwrap_or_default();
        // Fold visible long + short aliases into the matchable text
        // so users can find an arg by any name they remember.
        let mut display = arg_label(a);
        let long_aliases: Vec<&str> = a.get_visible_aliases().into_iter().flatten().collect();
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
        format!("{display}\t{tag}\t{help}")
    }));

    let opts = InteractiveOptions {
        multi: true,
        ..picker_opts(
            "args> ",
            vec![
                "Tab to mark args you want to provide; Enter to accept.".to_string(),
                "Required args are included even if not marked.".to_string(),
                format!("Pick `{NO_ARGS_SENTINEL}` to skip all optional args."),
            ],
        )
    };
    let lines = match tui::run(inputs, opts)? {
        Outcome::Selected { lines, .. } => lines,
        Outcome::Cancelled { .. } => return Err(Error::Cancelled),
    };

    // If the sentinel is anywhere in the result, the user opted out
    // of the multi-select; ignore everything else they may have marked
    // and let only the auto-included required args through.
    let user_marked: Vec<String> = if lines.iter().any(|l| l == NO_ARGS_SENTINEL) {
        Vec::new()
    } else {
        lines
            .into_iter()
            .map(|l| {
                // Strip the optional `(--alias, -x)` suffix to recover
                // the canonical label.
                let first_col = l.split('\t').next().unwrap_or(&l);
                first_col
                    .split_whitespace()
                    .next()
                    .unwrap_or(first_col)
                    .to_string()
            })
            .collect()
    };

    let mut marked_labels = user_marked;
    for a in args {
        let label = arg_label(a);
        if a.is_required_set() && !marked_labels.contains(&label) {
            marked_labels.push(label);
        }
    }

    let mut out = Vec::with_capacity(marked_labels.len());
    for label in &marked_labels {
        if let Some(a) = args.iter().find(|a| arg_label(a) == *label) {
            out.push(*a);
        }
    }
    Ok(out)
}

/// Prompt for one argument's value, returning the argv pieces to
/// append. `None` means "user opted to skip this optional arg".
fn prompt_for_arg(arg: &Arg) -> Result<Option<Vec<String>>, Error> {
    let label = arg_label(arg);

    match arg.get_action() {
        ArgAction::SetTrue | ArgAction::SetFalse => {
            // Boolean flag — the user already opted in by marking it.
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
                let v = read_line(&format!(
                    "{label} (Enter on empty line to stop): "
                ))?;
                if v.is_empty() {
                    break;
                }
                out.extend(arg_with_value(arg, v));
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

    // Free-form value via the line editor.
    let typed = read_line(&format!("{label}: "))?;
    if typed.is_empty() && !arg.is_required_set() {
        return Ok(None);
    }
    Ok(Some(arg_with_value(arg, typed)))
}

/// Return a list of paths to fuzzy-pick from for known path hints,
/// or `None` for hints that don't map to a walker (e.g. `Url`).
fn walker_for_hint(hint: ValueHint) -> Result<Option<Vec<String>>, Error> {
    let opts = match hint {
        ValueHint::FilePath | ValueHint::ExecutablePath => WalkerOpts {
            file: true,
            dir: false,
            hidden: false,
            follow: false,
        },
        ValueHint::DirPath => WalkerOpts {
            file: false,
            dir: true,
            hidden: false,
            follow: false,
        },
        ValueHint::AnyPath => WalkerOpts {
            file: true,
            dir: true,
            hidden: false,
            follow: false,
        },
        _ => return Ok(None),
    };
    Ok(Some(walk_files(Path::new("."), &opts)?))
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

/// Build the `["--long", "VALUE"]`, `["-X", "VALUE"]`, or `["VALUE"]`
/// (positional) argv slice for one argument.
fn arg_with_value(arg: &Arg, value: String) -> Vec<String> {
    if arg.is_positional() {
        vec![value]
    } else {
        vec![arg_flag_form(arg), value]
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
