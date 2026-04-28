//! `fuzzy-tui` — fzf-compatible fuzzy finder CLI.
//!
//! Today this only implements the non-interactive `--filter` flow:
//! read lines from stdin, run them through the [`Matcher`] façade,
//! print the matches. The interactive TUI is a follow-up.

mod tui;

use std::io::{self, BufRead, IsTerminal, Write};
use std::process::ExitCode;

use clap::{Parser, ValueEnum};

use fuzzy_matcher::{
    default_tiebreaks_for_scheme, sort_key, CaseMode, FuzzyAlgo, Matcher, MatcherOptions,
    PatternOptions, Scheme, Tiebreak,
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

    /// Comma-separated tiebreak chain (default depends on `--scheme`).
    /// Valid values: chunk, length, pathname, begin, end. Index is
    /// implicit (always last).
    #[arg(long, value_delimiter = ',')]
    tiebreak: Vec<TiebreakArg>,

    /// Print the score before each line (`<score>\t<line>`).
    #[arg(long)]
    show_score: bool,

    /// Highlight matched characters with ANSI bold red. Defaults to on
    /// when stdout is a tty and the pattern is non-empty.
    #[arg(long)]
    highlight: bool,

    /// Force-disable ANSI highlighting even on a tty.
    #[arg(long, conflicts_with = "highlight")]
    no_highlight: bool,

    /// Read NUL-delimited input lines instead of newline-delimited.
    #[arg(long, alias = "read-null")]
    read0: bool,

    /// Write NUL-delimited output lines instead of newline-delimited.
    #[arg(long, alias = "print-null")]
    print0: bool,
}

#[derive(Copy, Clone, Debug, ValueEnum)]
enum TiebreakArg {
    Chunk,
    Length,
    Pathname,
    Begin,
    End,
}

impl From<TiebreakArg> for Tiebreak {
    fn from(t: TiebreakArg) -> Self {
        match t {
            TiebreakArg::Chunk => Tiebreak::Chunk,
            TiebreakArg::Length => Tiebreak::Length,
            TiebreakArg::Pathname => Tiebreak::Pathname,
            TiebreakArg::Begin => Tiebreak::Begin,
            TiebreakArg::End => Tiebreak::End,
        }
    }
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

    if cli.filter.is_none() {
        return run_interactive(&cli);
    }
    let query = cli.filter.as_deref().unwrap();

    // Highlight default: tty and non-empty query, unless overridden.
    let stdout_is_tty = io::stdout().is_terminal();
    let highlight = if cli.no_highlight {
        false
    } else if cli.highlight {
        true
    } else {
        stdout_is_tty && !query.is_empty()
    };

    let opts = MatcherOptions {
        pattern: PatternOptions {
            fuzzy: !cli.exact,
            fuzzy_algo: cli.algo.into(),
            extended: !cli.no_extended,
            case_mode: cli.case.into(),
            normalize: cli.normalize,
            forward: true,
            with_pos: highlight,
        },
        scheme: cli.scheme.into(),
    };
    let matcher = Matcher::new(query, opts);

    // Pick the tiebreak chain: explicit `--tiebreak` overrides the
    // scheme default.
    let tiebreaks: Vec<Tiebreak> = if cli.tiebreak.is_empty() {
        default_tiebreaks_for_scheme(cli.scheme.into())
    } else {
        cli.tiebreak.iter().copied().map(Into::into).collect()
    };

    // Slurp stdin so we can hand the full slice to the parallel
    // matcher. This trades latency-to-first-result for throughput; for
    // a non-interactive `--filter` that's the right call.
    let stdin = io::stdin();
    let lines = if cli.read0 {
        match read_all_records(stdin.lock(), b'\0') {
            Ok(v) => v,
            Err(e) => {
                eprintln!("fuzzy-tui: failed reading stdin: {e}");
                return ExitCode::from(2);
            }
        }
    } else {
        match read_all_lines(stdin.lock()) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("fuzzy-tui: failed reading stdin: {e}");
                return ExitCode::from(2);
            }
        }
    };
    let separator: u8 = if cli.print0 { b'\0' } else { b'\n' };

    let stdout = io::stdout();
    let mut out = stdout.lock();
    let no_sort = cli.no_sort;

    let raw_hits = matcher.scan_par(&lines);
    // Build emission records with sort keys.
    struct Hit {
        key: Vec<u16>,
        score: i32,
        line: String,
        positions: Option<Vec<usize>>,
    }
    let mut hits: Vec<Hit> = raw_hits
        .into_iter()
        .map(|(idx, m)| {
            let line = lines[idx].clone();
            let mut key = sort_key(m.score, &m, &line, &tiebreaks);
            key.push(((idx as u32) >> 16) as u16);
            key.push(((idx as u32) & 0xFFFF) as u16);
            Hit {
                key,
                score: m.score,
                line,
                positions: m.positions,
            }
        })
        .collect();

    if !no_sort {
        hits.sort_by(|a, b| a.key.cmp(&b.key));
    }

    for hit in &hits {
        if cli.show_score {
            let _ = write!(out, "{}\t", hit.score);
        }
        match (highlight, hit.positions.as_ref()) {
            (true, Some(p)) if !p.is_empty() => {
                let _ = write_highlighted(&mut out, &hit.line, p);
            }
            _ => {
                let _ = out.write_all(hit.line.as_bytes());
            }
        }
        let _ = out.write_all(&[separator]);
    }

    ExitCode::SUCCESS
}

fn read_all_lines<R: BufRead>(reader: R) -> io::Result<Vec<String>> {
    let mut out = Vec::new();
    for line in reader.lines() {
        out.push(line?);
    }
    Ok(out)
}

/// Read records terminated by `sep`. Returns `String`s; non-UTF-8 input
/// is rejected (matches what `read_all_lines` would do via `BufRead::lines`).
fn read_all_records<R: BufRead>(mut reader: R, sep: u8) -> io::Result<Vec<String>> {
    let mut out = Vec::new();
    let mut buf = Vec::new();
    loop {
        buf.clear();
        let n = reader.read_until(sep, &mut buf)?;
        if n == 0 {
            break;
        }
        if buf.last() == Some(&sep) {
            buf.pop();
        }
        let s = String::from_utf8(std::mem::take(&mut buf))
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        out.push(s);
    }
    Ok(out)
}

fn run_interactive(cli: &Cli) -> ExitCode {
    let opts = MatcherOptions {
        pattern: PatternOptions {
            fuzzy: !cli.exact,
            fuzzy_algo: cli.algo.into(),
            extended: !cli.no_extended,
            case_mode: cli.case.into(),
            normalize: cli.normalize,
            forward: true,
            with_pos: true,
        },
        scheme: cli.scheme.into(),
    };

    let inputs = match tui::read_stdin() {
        Ok(v) => v,
        Err(e) => {
            eprintln!("fuzzy-tui: failed to read stdin: {e}");
            return ExitCode::from(2);
        }
    };

    let outcome = tui::run(
        inputs,
        tui::InteractiveOptions {
            matcher_opts: opts,
            initial_query: String::new(),
            scheme: cli.scheme.into(),
        },
    );
    match outcome {
        Ok(tui::Outcome::Selected(line)) => {
            let stdout = io::stdout();
            let mut out = stdout.lock();
            let _ = out.write_all(line.as_bytes());
            let _ = out.write_all(b"\n");
            ExitCode::SUCCESS
        }
        Ok(tui::Outcome::Cancelled) => ExitCode::from(130),
        Err(e) => {
            eprintln!("fuzzy-tui: tui error: {e}");
            ExitCode::from(2)
        }
    }
}

/// Write `line` with the rune positions in `positions` wrapped in
/// ANSI bold-red.
fn write_highlighted(
    out: &mut dyn Write,
    line: &str,
    positions: &[usize],
) -> io::Result<()> {
    const HL_ON: &[u8] = b"\x1b[1;31m";
    const HL_OFF: &[u8] = b"\x1b[0m";

    // Convert positions (rune indices) into a sorted, dedup'd set.
    let mut sorted: Vec<usize> = positions.to_vec();
    sorted.sort_unstable();
    sorted.dedup();

    let mut highlighting = false;
    let mut next = 0;
    for (idx, ch) in line.chars().enumerate() {
        let want = sorted.get(next).copied() == Some(idx);
        if want && !highlighting {
            out.write_all(HL_ON)?;
            highlighting = true;
        } else if !want && highlighting {
            out.write_all(HL_OFF)?;
            highlighting = false;
        }
        let mut buf = [0u8; 4];
        out.write_all(ch.encode_utf8(&mut buf).as_bytes())?;
        if want {
            next += 1;
        }
    }
    if highlighting {
        out.write_all(HL_OFF)?;
    }
    Ok(())
}
