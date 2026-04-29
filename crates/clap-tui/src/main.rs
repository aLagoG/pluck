//! Demo CLI for the `clap-tui` crate.
//!
//! Run normally:
//!     clap-tui-demo greet --name=World --loud
//!
//! Or drop into the picker:
//!     clap-tui-demo interactive
//!
//! The `interactive` subcommand calls `clap_tui::run` on this CLI's
//! own `Command`, so you get a fuzzy picker for the other subcommands
//! (`greet`, `add`, `list`) and prompts for their args. When the
//! picker closes we feed the assembled argv back to `Cli::parse_from`
//! and dispatch as if it had been typed.

use std::process::ExitCode;

use clap::{ArgAction, CommandFactory, Parser, Subcommand, ValueEnum};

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
    },
    /// Add two numbers and print the sum.
    Add {
        a: i64,
        b: i64,
    },
    /// Print a list in one of several formats.
    List {
        /// Output format.
        #[arg(long, value_enum, default_value_t = Format::Json)]
        format: Format,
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
    let cli = Cli::parse();
    match cli.cmd {
        Cmd::Greet { name, loud } => {
            let msg = format!("Hello, {name}");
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
        Cmd::List { format } => {
            match format {
                Format::Json => println!("[\"alpha\",\"beta\",\"gamma\"]"),
                Format::Yaml => println!("- alpha\n- beta\n- gamma"),
                Format::Toml => println!("items = [\"alpha\", \"beta\", \"gamma\"]"),
            }
            ExitCode::SUCCESS
        }
        Cmd::Interactive => match clap_tui::run(Cli::command()) {
            Ok(argv) => {
                eprintln!("clap-tui-demo: replaying as `{}`", argv.join(" "));
                let cli = Cli::parse_from(argv);
                // Recurse (without infinite loop — `Interactive` re-enters
                // the picker, which is fine).
                dispatch(cli)
            }
            Err(clap_tui::Error::Cancelled) => {
                eprintln!("cancelled");
                ExitCode::from(130)
            }
            Err(e) => {
                eprintln!("clap-tui-demo: {e}");
                ExitCode::from(1)
            }
        },
    }
}

/// Same as `main`, factored so the interactive path can dispatch
/// without re-parsing argv twice.
fn dispatch(cli: Cli) -> ExitCode {
    match cli.cmd {
        Cmd::Greet { name, loud } => {
            let msg = format!("Hello, {name}");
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
        Cmd::List { format } => {
            match format {
                Format::Json => println!("[\"alpha\",\"beta\",\"gamma\"]"),
                Format::Yaml => println!("- alpha\n- beta\n- gamma"),
                Format::Toml => println!("items = [\"alpha\", \"beta\", \"gamma\"]"),
            }
            ExitCode::SUCCESS
        }
        Cmd::Interactive => {
            eprintln!("already in interactive mode");
            ExitCode::from(1)
        }
    }
}
