//! Demo CLI for the `clap-tui` crate.
//!
//! Run normally:
//!     clap-tui-demo greet --name=World --loud
//!
//! Or drop into the picker:
//!     clap-tui-demo interactive
//!
//! The `interactive` subcommand calls `clap_tui::run` on this CLI's
//! own `Command`, gets back an argv, and dispatches it through
//! `Cli::parse_from` — same code path as if it had been typed.

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{ArgAction, CommandFactory, Parser, Subcommand, ValueEnum, ValueHint};

#[derive(Debug, Parser)]
#[command(name = "clap-tui-demo", version, about)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Debug, Subcommand)]
enum Cmd {
    /// Print a greeting to someone.
    Greet {
        /// The name to greet.
        #[arg(long)]
        name: String,
        /// Use uppercase + an exclamation mark.
        #[arg(long, action = ArgAction::SetTrue)]
        loud: bool,
        /// Suffix to append after each greeting; repeat for more.
        #[arg(long, action = ArgAction::Append)]
        suffix: Vec<String>,
    },
    /// Add two numbers and print the sum.
    Add { a: i64, b: i64 },
    /// Print a list in one of several formats, optionally to a file.
    List {
        /// Output format.
        #[arg(long, value_enum, default_value_t = Format::Json)]
        format: Format,
        /// Optional output file. Without it, results go to stdout.
        #[arg(long, value_hint = ValueHint::FilePath)]
        out: Option<PathBuf>,
        /// Increase verbosity. -v / -vv / -vvv.
        #[arg(short, action = ArgAction::Count)]
        verbose: u8,
    },
    /// Re-launch in interactive mode (drives `clap_tui::run`).
    Interactive,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum Format {
    Json,
    Yaml,
    Toml,
}

fn main() -> ExitCode {
    // Two equivalent ways to enter interactive mode:
    //   - the `interactive` subcommand (handled by clap)
    //   - the `--interactive` / `-i` flag anywhere in argv (handled here)
    if clap_tui::wants_interactive(std::env::args()) {
        return enter_interactive();
    }
    dispatch(Cli::parse())
}

fn enter_interactive() -> ExitCode {
    match clap_tui::run(Cli::command()) {
        Ok(argv) => {
            eprintln!("clap-tui-demo: replaying as `{}`", argv.join(" "));
            dispatch(Cli::parse_from(argv))
        }
        Err(clap_tui::Error::Cancelled) => {
            eprintln!("cancelled");
            ExitCode::from(130)
        }
        Err(e) => {
            eprintln!("clap-tui-demo: {e}");
            ExitCode::from(1)
        }
    }
}

fn dispatch(cli: Cli) -> ExitCode {
    match cli.cmd {
        Cmd::Greet { name, loud, suffix } => {
            let mut msg = format!("Hello, {name}");
            for s in &suffix {
                msg.push_str(s);
            }
            if loud {
                println!("{}!", msg.to_uppercase());
            } else {
                println!("{msg}");
            }
            ExitCode::SUCCESS
        }
        Cmd::Add { a, b } => {
            println!("{}", a + b);
            ExitCode::SUCCESS
        }
        Cmd::List { format, out, verbose } => {
            if verbose >= 2 {
                eprintln!("verbosity={verbose}, format={format:?}, out={out:?}");
            }
            let body = match format {
                Format::Json => "[\"alpha\",\"beta\",\"gamma\"]\n".to_string(),
                Format::Yaml => "- alpha\n- beta\n- gamma\n".to_string(),
                Format::Toml => "items = [\"alpha\", \"beta\", \"gamma\"]\n".to_string(),
            };
            match out {
                Some(path) => {
                    if let Err(e) = std::fs::write(&path, body) {
                        eprintln!("write {}: {e}", path.display());
                        return ExitCode::from(1);
                    }
                }
                None => print!("{body}"),
            }
            ExitCode::SUCCESS
        }
        Cmd::Interactive => enter_interactive(),
    }
}
