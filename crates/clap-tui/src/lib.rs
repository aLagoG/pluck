//! Drop a fuzzy-finding TUI in front of any clap-based CLI.
//!
//! Pass a [`clap::Command`] to [`run`]; the function walks the
//! command's introspection API, prompts the user via fuzzy-tui's
//! picker (for subcommands and `possible_values` arguments) or a
//! plain crossterm line editor (for free-form values), and returns
//! the assembled argv ready to feed back to clap:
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
//! v1 covers: subcommand selection (recursive), arguments with
//! `possible_values` (fuzzy pick), free-form positional + value
//! arguments (text prompt), and bool flags (yes/no prompt). Anything
//! else is left unset — clap's normal validation kicks in afterwards.

use std::io::{self, Write};

use clap::{Arg, ArgAction, Command};
use crossterm::{
    cursor,
    event::{self, Event, KeyCode, KeyModifiers},
    style::{Print, ResetColor, SetForegroundColor},
    terminal,
    QueueableCommand,
};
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
    // `current` always points to the deepest selected subcommand.
    let mut current = cmd;
    loop {
        let subs: Vec<&Command> = current.get_subcommands().collect();
        if subs.is_empty() {
            break;
        }
        let picked = pick_subcommand(&subs)?;
        argv.push(picked.to_string());
        // Move into the picked subcommand so the next iteration sees
        // its own sub-subcommands and args.
        let next = current
            .find_subcommand(&picked)
            .expect("picker only returns names from get_subcommands")
            .clone();
        current = next;
    }

    // Now `current` is the leaf command. Prompt for its arguments.
    for arg in current.get_arguments() {
        // Skip clap's auto-injected `--help` / `--version`.
        if matches!(arg.get_id().as_str(), "help" | "version") {
            continue;
        }
        if let Some(pieces) = prompt_for_arg(arg)? {
            argv.extend(pieces);
        }
    }

    Ok(argv)
}

/// Show a fuzzy picker over `subs` and return the selected name.
fn pick_subcommand(subs: &[&Command]) -> Result<String, Error> {
    let inputs: Vec<String> = subs
        .iter()
        .map(|sc| {
            let about = sc
                .get_about()
                .map(|s| s.to_string())
                .unwrap_or_default();
            // `\t` separator — `with_nth` is set so display strips
            // the second column out for matching alignment, and we
            // recover the name by splitting on TAB.
            format!("{}\t{}", sc.get_name(), about)
        })
        .collect();

    let opts = InteractiveOptions {
        prompt: "subcommand> ".to_string(),
        header_lines: vec!["pick a subcommand (Esc to cancel)".to_string()],
        ..InteractiveOptions::default()
    };
    match tui::run(inputs, opts)? {
        Outcome::Selected { lines, .. } => {
            let line = lines.into_iter().next().ok_or(Error::Cancelled)?;
            Ok(line.split('\t').next().unwrap_or(&line).to_string())
        }
        Outcome::Cancelled { .. } => Err(Error::Cancelled),
    }
}

/// Prompt for one argument. Returns the argv pieces to append (e.g.
/// `["--profile", "release"]` or `["src/main.rs"]`), or `None` if the
/// user chose to skip an optional arg.
fn prompt_for_arg(arg: &Arg) -> Result<Option<Vec<String>>, Error> {
    let id = arg.get_id().as_str();
    let required = arg.is_required_set();
    let label = arg_label(arg);

    // Boolean flags (--verbose, --no-default, …): yes/no prompt.
    if matches!(arg.get_action(), ArgAction::SetTrue | ArgAction::SetFalse) {
        let included = yes_no_prompt(&format!("set {label}?"), false)?;
        return Ok(if included {
            Some(vec![format!("--{id}")])
        } else {
            None
        });
    }

    // Arguments with a fixed set of possible values: fuzzy-pick.
    if let Some(values) = arg.get_possible_values().into_iter().next().map(|_| {
        arg.get_possible_values()
            .iter()
            .map(|pv| pv.get_name().to_string())
            .collect::<Vec<_>>()
    }) {
        if !values.is_empty() {
            let opts = InteractiveOptions {
                prompt: format!("{label}> "),
                header_lines: vec![format!("pick a value for {label}")],
                ..InteractiveOptions::default()
            };
            return match tui::run(values, opts)? {
                Outcome::Selected { lines, .. } => {
                    let v = lines.into_iter().next().ok_or(Error::Cancelled)?;
                    Ok(Some(arg_with_value(arg, v)))
                }
                Outcome::Cancelled { .. } if !required => Ok(None),
                Outcome::Cancelled { .. } => Err(Error::Cancelled),
            };
        }
    }

    // Free-form value: simple line editor on the controlling tty.
    let suffix = if required { "" } else { " (optional, Enter to skip)" };
    let typed = read_line(&format!("{label}{suffix}: "))?;
    if typed.is_empty() && !required {
        return Ok(None);
    }
    Ok(Some(arg_with_value(arg, typed)))
}

/// Build the `["--name", "VALUE"]` (or `["VALUE"]` for positional)
/// argv slice for one argument.
fn arg_with_value(arg: &Arg, value: String) -> Vec<String> {
    if arg.is_positional() {
        vec![value]
    } else {
        vec![format!("--{}", arg.get_id().as_str()), value]
    }
}

fn arg_label(arg: &Arg) -> String {
    if arg.is_positional() {
        format!("<{}>", arg.get_id())
    } else {
        format!("--{}", arg.get_id())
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
    // Print the prompt, leave the cursor right after it.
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
                        // Erase one cell visually.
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

/// Yes/no prompt (default Y when `default_yes`, default N otherwise).
fn yes_no_prompt(question: &str, default_yes: bool) -> Result<bool, Error> {
    let suffix = if default_yes { " [Y/n] " } else { " [y/N] " };
    let answer = read_line(&format!("{question}{suffix}"))?;
    let trimmed = answer.trim().to_ascii_lowercase();
    Ok(match trimmed.as_str() {
        "" => default_yes,
        "y" | "yes" => true,
        _ => false,
    })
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
}
