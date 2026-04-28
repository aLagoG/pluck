//! `fuzzy-tui` — fzf-compatible fuzzy finder CLI.
//!
//! Today this only implements the non-interactive `--filter` flow:
//! read lines from stdin, score them against a query, print matches
//! (highest score first by default). The interactive TUI is a
//! follow-up.

use std::io::{self, BufRead, Write};
use std::process::ExitCode;

use clap::{Parser, ValueEnum};

use fuzzy_matcher::algo::{
    exact_match_naive, fuzzy_match_v1, fuzzy_match_v2, MatchFn, MatchResult,
};
use fuzzy_matcher::{Chars, Scheme, Scoring};

/// fzf-compatible fuzzy finder.
#[derive(Debug, Parser)]
#[command(version, about, long_about = None, disable_help_flag = false)]
struct Cli {
    /// Print matches for the given query and exit (mirrors fzf's `-f`).
    /// Required for now since the interactive TUI isn't implemented.
    #[arg(short = 'f', long = "filter")]
    filter: Option<String>,

    /// Matching algorithm.
    #[arg(long, value_enum, default_value_t = Algo::V2)]
    algo: Algo,

    /// Case-matching policy. `smart` is case-insensitive unless the
    /// pattern contains an uppercase character (matches fzf's default).
    #[arg(long, value_enum, default_value_t = CaseMode::Smart)]
    case: CaseMode,

    /// Strip diacritics before matching, so "danco" matches "Danço".
    #[arg(long)]
    normalize: bool,

    /// Scoring scheme. `path` and `history` shift bonus weights to favour
    /// the kind of items those streams typically contain.
    #[arg(long, value_enum, default_value_t = SchemeArg::Default)]
    scheme: SchemeArg,

    /// Match exact substrings instead of fuzzy.
    #[arg(short = 'e', long)]
    exact: bool,

    /// Sort results by descending score (default). Pass `--no-sort` to
    /// preserve input order for matched lines.
    #[arg(long)]
    no_sort: bool,

    /// Print the score before each line (`<score>\t<line>`).
    #[arg(long)]
    show_score: bool,
}

#[derive(Copy, Clone, Debug, ValueEnum)]
enum Algo {
    V1,
    V2,
}

#[derive(Copy, Clone, Debug, ValueEnum)]
enum CaseMode {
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

    let scoring = Scoring::init(cli.scheme.into());
    let case_sensitive = match cli.case {
        CaseMode::Respect => true,
        CaseMode::Ignore => false,
        // Smart-case: if the user typed any uppercase character, switch on.
        CaseMode::Smart => query.chars().any(|c| c.is_uppercase()),
    };
    let pattern: Vec<char> = if case_sensitive {
        query.chars().collect()
    } else {
        query.chars().flat_map(|c| c.to_lowercase()).collect()
    };

    let matcher: MatchFn = if cli.exact {
        exact_match_naive
    } else {
        match cli.algo {
            Algo::V1 => fuzzy_match_v1,
            Algo::V2 => fuzzy_match_v2,
        }
    };

    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = stdout.lock();
    let normalize = cli.normalize;
    let no_sort = cli.no_sort;

    let mut hits: Vec<(MatchResult, String)> = Vec::new();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let chars = Chars::from_str(&line);
        let (res, _) = matcher(
            &scoring,
            case_sensitive,
            normalize,
            true,
            &chars,
            &pattern,
            false,
            None,
        );
        if res.start < 0 {
            continue;
        }
        if no_sort {
            // Stream straight through.
            if cli.show_score {
                let _ = writeln!(out, "{}\t{}", res.score, line);
            } else {
                let _ = writeln!(out, "{}", line);
            }
        } else {
            hits.push((res, line));
        }
    }

    if !no_sort {
        // Stable descending sort: higher score first, then by length
        // (shorter first), then by the lexicographic input order. This
        // matches fzf's default tiebreak chain (`--tiebreak=length`).
        hits.sort_by(|a, b| {
            b.0.score
                .cmp(&a.0.score)
                .then_with(|| a.1.len().cmp(&b.1.len()))
                .then_with(|| a.1.cmp(&b.1))
        });
        for (res, line) in &hits {
            if cli.show_score {
                let _ = writeln!(out, "{}\t{}", res.score, line);
            } else {
                let _ = writeln!(out, "{}", line);
            }
        }
    }

    ExitCode::SUCCESS
}
