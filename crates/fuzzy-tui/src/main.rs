//! `fuzzy-tui` — fzf-compatible fuzzy finder CLI.
//!
//! Today this only implements the non-interactive `--filter` flow:
//! read lines from stdin, run them through the [`Matcher`] façade,
//! print the matches. The interactive TUI is a follow-up.

use std::io::{self, BufRead, Write};
use std::process::ExitCode;

use clap::{Parser, ValueEnum};

use fuzzy_matcher::{
    CaseMode, FuzzyAlgo, Matcher, MatcherOptions, PatternOptions, Scheme,
};

/// fzf-compatible fuzzy finder.
#[derive(Debug, Parser)]
#[command(version, about, long_about = None, disable_help_flag = false)]
struct Cli {
    /// Print matches for the given query and exit (mirrors fzf's `-f`).
    /// Required for now since the interactive TUI isn't implemented.
    #[arg(short = 'f', long = "filter")]
    filter: Option<String>,

    /// Matching algorithm.
    #[arg(long, value_enum, default_value_t = AlgoArg::V2)]
    algo: AlgoArg,

    /// Case-matching policy. `smart` is case-insensitive unless the
    /// pattern contains an uppercase character (matches fzf's default).
    #[arg(long, value_enum, default_value_t = CaseArg::Smart)]
    case: CaseArg,

    /// Strip diacritics before matching, so "danco" matches "Danço".
    #[arg(long)]
    normalize: bool,

    /// Scoring scheme. `path` and `history` shift bonus weights to favour
    /// the kind of items those streams typically contain.
    #[arg(long, value_enum, default_value_t = SchemeArg::Default)]
    scheme: SchemeArg,

    /// Treat every term as exact-substring instead of fuzzy.
    #[arg(short = 'e', long)]
    exact: bool,

    /// Disable extended-mode parsing (no `'`, `^`, `$`, `!`, `|`).
    #[arg(long = "no-extended", short = 'x')]
    no_extended: bool,

    /// Sort results by descending score (default). Pass `--no-sort` to
    /// preserve input order for matched lines.
    #[arg(long)]
    no_sort: bool,

    /// Print the score before each line (`<score>\t<line>`).
    #[arg(long)]
    show_score: bool,
}

#[derive(Copy, Clone, Debug, ValueEnum)]
enum AlgoArg {
    V1,
    V2,
}

#[derive(Copy, Clone, Debug, ValueEnum)]
enum CaseArg {
    Smart,
    Ignore,
    Respect,
}

#[derive(Copy, Clone, Debug, ValueEnum)]
enum SchemeArg {
    Default,
    Path,
    History,
}

impl From<AlgoArg> for FuzzyAlgo {
    fn from(a: AlgoArg) -> Self {
        match a {
            AlgoArg::V1 => FuzzyAlgo::V1,
            AlgoArg::V2 => FuzzyAlgo::V2,
        }
    }
}

impl From<CaseArg> for CaseMode {
    fn from(c: CaseArg) -> Self {
        match c {
            CaseArg::Smart => CaseMode::Smart,
            CaseArg::Ignore => CaseMode::Ignore,
            CaseArg::Respect => CaseMode::Respect,
        }
    }
}

impl From<SchemeArg> for Scheme {
    fn from(s: SchemeArg) -> Scheme {
        match s {
            SchemeArg::Default => Scheme::Default,
            SchemeArg::Path => Scheme::Path,
            SchemeArg::History => Scheme::History,
        }
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let Some(query) = cli.filter.as_deref() else {
        eprintln!(
            "fuzzy-tui: interactive mode is not implemented yet — pass `--filter QUERY` to use the non-interactive path."
        );
        return ExitCode::from(2);
    };

    let opts = MatcherOptions {
        pattern: PatternOptions {
            fuzzy: !cli.exact,
            fuzzy_algo: cli.algo.into(),
            extended: !cli.no_extended,
            case_mode: cli.case.into(),
            normalize: cli.normalize,
            forward: true,
            with_pos: false,
        },
        scheme: cli.scheme.into(),
    };
    let mut matcher = Matcher::new(query, opts);

    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = stdout.lock();
    let no_sort = cli.no_sort;

    let mut hits: Vec<(i32, String)> = Vec::new();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let Some(m) = matcher.match_str(&line) else { continue };
        if no_sort {
            if cli.show_score {
                let _ = writeln!(out, "{}\t{}", m.score, line);
            } else {
                let _ = writeln!(out, "{}", line);
            }
        } else {
            hits.push((m.score, line));
        }
    }

    if !no_sort {
        // Default tiebreak: score desc, then length asc, then byte order.
        hits.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then_with(|| a.1.len().cmp(&b.1.len()))
                .then_with(|| a.1.cmp(&b.1))
        });
        for (score, line) in &hits {
            if cli.show_score {
                let _ = writeln!(out, "{}\t{}", score, line);
            } else {
                let _ = writeln!(out, "{}", line);
            }
        }
    }

    ExitCode::SUCCESS
}
