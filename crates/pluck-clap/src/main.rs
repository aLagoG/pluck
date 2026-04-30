//! Demo CLI for the `pluck-clap` crate.
//!
//! Run normally:
//!     pluck-clap-demo greet --name=World --loud
//!
//! Drop into the picker by any of:
//!     pluck-clap-demo interactive
//!     pluck-clap-demo --interactive
//!     pluck-clap-demo -i
//!     CLAP_TUI=1 pluck-clap-demo
//!
//! The whole integration is one line — `pluck_clap::parse::<Cli>()`
//! is a drop-in for `Cli::parse()`. pluck-clap detects the trigger
//! tokens, drops into the picker if present, and otherwise hands
//! off to clap. The triggers themselves are filtered from the
//! picker so they don't appear as selectable subcommands/flags.

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{ArgAction, Parser, Subcommand, ValueEnum, ValueHint};

#[derive(Debug, Parser)]
#[command(name = "pluck-clap-demo", version, about)]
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
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum Format {
    Json,
    Yaml,
    Toml,
}

fn main() -> ExitCode {
    dispatch(pluck_clap::parse::<Cli>())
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
    }
}
