//! `fuzzy-tui` — fzf-compatible fuzzy finder CLI.
//!
//! Today this only implements the non-interactive `--filter` flow:
//! read lines from stdin, run them through the [`Matcher`] façade,
//! print the matches. The interactive TUI is a follow-up.

mod ansi;
mod keymap;
mod tui;

use std::io::{self, BufRead, IsTerminal, Write};
use std::process::ExitCode;

use clap::{Parser, ValueEnum};

use fuzzy_matcher::{
    default_tiebreaks_for_scheme, parse_ranges, sort_key, CaseMode, Delimiter, FuzzyAlgo, Matcher,
    MatcherOptions, PatternOptions, Range, Scheme, Tiebreak,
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

    /// Initial query in interactive mode (the user can edit it).
    #[arg(short = 'q', long)]
    query: Option<String>,

    /// In interactive mode, auto-accept if exactly one item matches.
    #[arg(short = '1', long = "select-1")]
    select_1: bool,

    /// In interactive mode, exit with no output if no items match.
    #[arg(short = '0', long = "exit-0")]
    exit_0: bool,

    /// Print the final query before the selected item(s).
    #[arg(long)]
    print_query: bool,

    /// Allow selecting multiple items in interactive mode (Tab to mark).
    /// On accept, every marked item is printed; if nothing is marked,
    /// the cursor item is printed (matches fzf).
    #[arg(short = 'm', long)]
    multi: bool,

    /// Custom prompt string. Default is `> `.
    #[arg(long, default_value = "> ")]
    prompt: String,

    /// Fixed header lines shown above the list (newline-separated).
    #[arg(long)]
    header: Option<String>,

    /// Reverse layout — prompt at the top, list below.
    #[arg(long)]
    reverse: bool,

    /// TUI pane height in rows (default 20).
    #[arg(long, default_value_t = 20)]
    height: u16,

    /// Wrap the cursor: Up at the first row jumps to the last, Down
    /// at the last jumps to the first.
    #[arg(long)]
    cycle: bool,

    /// Color scheme. Either a preset (`dark`, `light`, `no-color`) or
    /// a comma-separated list of overrides like
    /// `prompt:cyan,info:yellow,hl:red,marker:magenta,pointer:cyan,header:cyan`.
    /// A preset followed by overrides also works:
    /// `--color light,prompt:9`.
    #[arg(long)]
    color: Option<String>,

    /// Strip ANSI escape sequences from input lines for matching, but
    /// preserve them in the rendered output (so `ls --color`-style
    /// streams stay coloured).
    #[arg(long)]
    ansi: bool,

    /// Status line placement.
    #[arg(long, value_enum, default_value_t = InfoArg::Default)]
    info: InfoArg,

    /// Shortcut for `--info hidden`.
    #[arg(long)]
    no_info: bool,

    /// Field delimiter (string or regex). Default is awk-style
    /// whitespace runs.
    #[arg(short = 'd', long)]
    delimiter: Option<String>,

    /// Comma-separated 1-based field selection (`--nth 2`, `--nth 2..`,
    /// `--nth -2..`, `--nth 2..3,5`). Negative indices count from the
    /// end. When set, the matcher scores against the joined fields
    /// rather than the whole line.
    #[arg(short = 'n', long)]
    nth: Option<String>,

    /// Transform what's *shown* in the TUI list using the same range
    /// syntax as `--nth`. Doesn't affect matching or accepted output —
    /// purely a display projection. Honoured by interactive mode only.
    #[arg(long)]
    with_nth: Option<String>,

    /// Whitespace OUTSIDE the border, inside the pane. `T`, `T,LR`, or
    /// `T,R,B,L` (top, right, bottom, left).
    #[arg(long)]
    margin: Option<String>,

    /// Whitespace INSIDE the border, around the content. Same format
    /// as `--margin`.
    #[arg(long)]
    padding: Option<String>,

    /// Border style: none (default), sharp, rounded, bold, double.
    #[arg(long, value_enum, default_value_t = BorderArg::None)]
    border: BorderArg,

    /// Optional text to overlay on the top border (visible only when
    /// `--border` is set).
    #[arg(long)]
    border_label: Option<String>,

    /// Number of blank rows between items in the list (default 0).
    #[arg(long, default_value_t = 0)]
    gap: u16,

    /// Truncation marker shown when a line is too wide for the pane.
    /// Default `..`.
    #[arg(long, default_value = "..")]
    ellipsis: String,

    /// Highlight the entire cursor row with reverse video, not just
    /// the matched chars.
    #[arg(long)]
    highlight_line: bool,

    /// Drop bold attribute everywhere in the TUI.
    #[arg(long)]
    no_bold: bool,

    /// Use ASCII glyphs (`>`, `*`) instead of any Unicode pointer /
    /// marker characters.
    #[arg(long)]
    no_unicode: bool,

    /// Tab stop in display columns (default 8). Tabs in input lines
    /// expand to the next multiple of this value.
    #[arg(long, default_value_t = 8)]
    tabstop: u16,

    /// Disable mouse handling (clicks + scroll). On by default.
    #[arg(long)]
    no_mouse: bool,

    /// Custom key bindings. Format: `KEY:ACTION[+ACTION,...]`.
    /// Repeatable; later flags override earlier ones for the same key.
    /// Example: `--bind 'ctrl-a:beginning-of-line,ctrl-e:end-of-line'`
    #[arg(long)]
    bind: Vec<String>,

    /// Comma-separated list of additional accept keys. When one of
    /// these is pressed, fuzzy-tui exits as if Enter was pressed AND
    /// prints the key name on the very first output line (mirrors
    /// fzf's --expect). Useful for shell scripts that branch on
    /// "what did the user actually press?".
    #[arg(long)]
    expect: Option<String>,

    /// Shell command to run on the cursor item. `{}` in the command is
    /// replaced with the item's text (shell-quoted). Output is shown
    /// in a side pane and refreshed on every cursor move.
    /// Example: `--preview 'bat --color=always {}'`
    #[arg(long)]
    preview: Option<String>,

    /// Where the preview pane sits and how big it is.
    /// Format: `[POSITION][:SIZE]` where POSITION is `right` (default),
    /// `left`, `up`, or `down`, and SIZE is a percentage like `50%`
    /// or a fixed column/row count like `30`.
    #[arg(long, default_value = "right:50%")]
    preview_window: String,

    /// Reverse input order (`history | fuzzy-tui --tac` shows most-
    /// recent first).
    #[arg(long)]
    tac: bool,

    /// Synchronously read all input before starting the UI / scoring.
    /// We already do this — the flag is accepted for fzf
    /// compatibility and as a forward-compatible no-op once streaming
    /// input lands.
    #[arg(long)]
    sync: bool,

    /// Shell command to produce input. When stdin is a tty and this
    /// is set (or the FUZZY_TUI_DEFAULT_COMMAND env var is set), the
    /// matcher reads the command's stdout instead of waiting on
    /// stdin. Saves typing pipelines (`fuzzy-tui --cmd 'find . -type f'`).
    #[arg(long, env = "FUZZY_TUI_DEFAULT_COMMAND")]
    cmd: Option<String>,

    /// Print bash key-bindings + completion script to stdout, then
    /// exit. Source it in your `.bashrc` to wire Ctrl-T / Ctrl-R /
    /// Alt-C into your shell.
    #[arg(long, exclusive = true)]
    bash: bool,

    /// Print zsh key-bindings + completion script to stdout, then exit.
    #[arg(long, exclusive = true)]
    zsh: bool,

    /// Print fish key-bindings + completion script to stdout, then exit.
    #[arg(long, exclusive = true)]
    fish: bool,

    /// Persistent query history file. On startup, accept-on-exit appends
    /// the final query; previous-history / next-history actions walk
    /// the file. When set, Ctrl-P / Ctrl-N default to history navigation
    /// instead of moving the list cursor.
    #[arg(long)]
    history: Option<String>,

    /// Cap the on-disk history at this many entries (default 1000).
    #[arg(long, default_value_t = 1000)]
    history_size: usize,

    /// What the built-in walker emits: comma-separated subset of
    /// `file`, `dir`, `hidden`, `follow`. Default `file,hidden,follow`
    /// (matches fzf). Only consulted when stdin is a tty *and* no
    /// `--cmd` is set.
    #[arg(long, default_value = "file,hidden,follow")]
    walker: String,

    /// Root directory for the built-in walker (default current dir).
    #[arg(long, default_value = ".")]
    walker_root: String,

    /// Run inside a tmux popup. Requires `$TMUX` to be set. Optional
    /// argument is `[POS][,WIDTH,HEIGHT]` where POS is `center` (default)
    /// and W/H are tmux size specs (e.g. `80%`, `40`). Bare `--tmux`
    /// uses `center,80%,60%`.
    #[arg(long, num_args = 0..=1, default_missing_value = "center,80%,60%")]
    tmux: Option<String>,

    /// Internal: marks the inner invocation when we relaunch ourselves
    /// inside a tmux popup, so we don't recurse forever.
    #[arg(long, hide = true)]
    no_tmux: bool,

    /// Disable filtering: every input is "matched" with score 0
    /// regardless of the query. The query buffer still updates and
    /// fires --bind actions, so you can build live-grep / wrapper UIs
    /// where some other process consumes the query.
    #[arg(long)]
    phony: bool,

    /// Start with matching disabled (toggle later via the
    /// `enable-search` / `disable-search` / `toggle-search` actions).
    /// Different from --phony in that the user can flip it at runtime.
    #[arg(long)]
    disabled: bool,

    /// Keep the cursor on the same item across rescans (e.g. while
    /// typing refines results). Without this, the cursor stays at
    /// the same numeric position and may end up pointing at a
    /// different item.
    #[arg(long)]
    track: bool,

    /// Don't set the terminal window title (default: set it to
    /// `fuzzy-tui` while running and restore on exit).
    #[arg(long)]
    no_title: bool,
}

#[derive(Copy, Clone, Debug, ValueEnum)]
enum BorderArg {
    None,
    Sharp,
    Rounded,
    Bold,
    Double,
}

impl From<BorderArg> for tui::BorderStyle {
    fn from(b: BorderArg) -> Self {
        match b {
            BorderArg::None => tui::BorderStyle::None,
            BorderArg::Sharp => tui::BorderStyle::Sharp,
            BorderArg::Rounded => tui::BorderStyle::Rounded,
            BorderArg::Bold => tui::BorderStyle::Bold,
            BorderArg::Double => tui::BorderStyle::Double,
        }
    }
}

#[derive(Copy, Clone, Debug, ValueEnum)]
enum InfoArg {
    Default,
    Inline,
    Hidden,
}

impl From<InfoArg> for tui::InfoMode {
    fn from(i: InfoArg) -> Self {
        match i {
            InfoArg::Default => tui::InfoMode::Default,
            InfoArg::Inline => tui::InfoMode::Inline,
            InfoArg::Hidden => tui::InfoMode::Hidden,
        }
    }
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

// Upstream's key-binding + completion scripts. Embedded at build time
// from the fzf-0.72.0 checkout in this repo; on emit we rename the
// binary references from `fzf` to `fuzzy-tui` so the scripts call us.
const BASH_KEY_BINDINGS: &str =
    include_str!("../../../fzf-0.72.0/shell/key-bindings.bash");
const BASH_COMPLETION: &str =
    include_str!("../../../fzf-0.72.0/shell/completion.bash");
const ZSH_KEY_BINDINGS: &str =
    include_str!("../../../fzf-0.72.0/shell/key-bindings.zsh");
const ZSH_COMPLETION: &str =
    include_str!("../../../fzf-0.72.0/shell/completion.zsh");
const FISH_KEY_BINDINGS: &str =
    include_str!("../../../fzf-0.72.0/shell/key-bindings.fish");

fn print_shell_script(label: &str, script: &str) {
    let renamed = script.replace("fzf", "fuzzy-tui");
    println!("### {label} ###");
    println!("{}", renamed.trim());
    println!("### end: {label} ###");
}

fn main() -> ExitCode {
    let cli = parse_cli();

    // --tmux: relaunch ourselves inside a popup with stdin/stdout
    // stitched through temp files. Skip when --no-tmux is set (the
    // inner invocation we just spawned).
    if cli.tmux.is_some() && !cli.no_tmux {
        if std::env::var_os("TMUX").is_some() {
            return relaunch_in_tmux_popup(&cli);
        }
        eprintln!("fuzzy-tui: --tmux requires $TMUX to be set");
        return ExitCode::from(2);
    }

    if cli.bash {
        print_shell_script("key-bindings.bash", BASH_KEY_BINDINGS);
        print_shell_script("completion.bash", BASH_COMPLETION);
        return ExitCode::SUCCESS;
    }
    if cli.zsh {
        print_shell_script("key-bindings.zsh", ZSH_KEY_BINDINGS);
        print_shell_script("completion.zsh", ZSH_COMPLETION);
        return ExitCode::SUCCESS;
    }
    if cli.fish {
        print_shell_script("key-bindings.fish", FISH_KEY_BINDINGS);
        return ExitCode::SUCCESS;
    }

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

    let (delimiter, nth) = match parse_field_options(&cli) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("fuzzy-tui: {e}");
            return ExitCode::from(2);
        }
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
        delimiter,
        nth,
        phony: cli.phony,
    };
    let matcher = Matcher::new(query, opts);

    // Pick the tiebreak chain: explicit `--tiebreak` overrides the
    // scheme default.
    let tiebreaks: Vec<Tiebreak> = if cli.tiebreak.is_empty() {
        default_tiebreaks_for_scheme(cli.scheme.into())
    } else {
        cli.tiebreak.iter().copied().map(Into::into).collect()
    };

    // Zero-copy ingest: read the whole input into one Vec<u8>, scan
    // for newlines (or NULs) via memchr, slice into &str lines that
    // borrow from the buffer. Saves 1 String allocation per line on
    // huge inputs (~25-30 % wall-time win on 1M-line `--filter`
    // benches with light matchers).
    let buf = match read_input_buffer(&cli) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("fuzzy-tui: failed reading input: {e}");
            return ExitCode::from(2);
        }
    };
    let mut lines = match buffer_to_lines(&buf, cli.read0) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("fuzzy-tui: input is not valid UTF-8: {e}");
            return ExitCode::from(2);
        }
    };
    if cli.tac {
        lines.reverse();
    }
    let separator: u8 = if cli.print0 { b'\0' } else { b'\n' };

    let stdout = io::stdout();
    let mut out = stdout.lock();
    let no_sort = cli.no_sort;

    let raw_hits = matcher.scan_par(&lines);
    // Hit borrows the line from `buf` for the lifetime of this
    // function — no per-match String clone.
    struct Hit<'a> {
        key: Vec<u16>,
        score: i32,
        line: &'a str,
        positions: Option<Vec<usize>>,
    }
    let mut hits: Vec<Hit> = raw_hits
        .into_iter()
        .map(|(idx, m)| {
            let line = lines[idx];
            let mut key = sort_key(m.score, &m, line, &tiebreaks);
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
                let _ = write_highlighted(&mut out, hit.line, p);
            }
            _ => {
                let _ = out.write_all(hit.line.as_bytes());
            }
        }
        let _ = out.write_all(&[separator]);
    }

    if hits.is_empty() {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

/// Read the entire input as one byte buffer. Used by the `--filter`
/// path to feed scan_par with zero-copy `&str` slices.
fn read_input_buffer(cli: &Cli) -> io::Result<Vec<u8>> {
    use std::io::Read;
    let stdin_is_tty = io::stdin().is_terminal();
    if stdin_is_tty {
        if let Some(cmd) = cli.cmd.as_deref() {
            return read_command_bytes(cmd);
        }
        let opts = parse_walker_flags(&cli.walker)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
        let lines = walk_files(std::path::Path::new(&cli.walker_root), &opts)?;
        // Walker returns owned Strings; concat with newlines so the
        // splitter sees them as records. Cost: one big alloc instead
        // of N tiny ones. Defer per-entry zero-copy to a future pass.
        return Ok(lines.join("\n").into_bytes());
    }
    let mut buf = Vec::new();
    io::stdin().read_to_end(&mut buf)?;
    Ok(buf)
}

fn read_command_bytes(cmd: &str) -> io::Result<Vec<u8>> {
    use std::process::{Command, Stdio};
    let out = Command::new("sh")
        .arg("-c")
        .arg(cmd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .output()?;
    Ok(out.stdout)
}

/// Split a UTF-8 buffer into borrowed line slices. Validates UTF-8
/// once for the whole buffer; per-line slicing is then zero-copy.
/// Drops the trailing empty record produced by an EOF terminator.
fn buffer_to_lines<'a>(
    buf: &'a [u8],
    null_delim: bool,
) -> Result<Vec<&'a str>, std::str::Utf8Error> {
    let s = std::str::from_utf8(buf)?;
    if s.is_empty() {
        return Ok(Vec::new());
    }
    let sep = if null_delim { '\0' } else { '\n' };
    let mut lines: Vec<&str> = s.split(sep).collect();
    if lines.last() == Some(&"") {
        lines.pop();
    }
    Ok(lines)
}

/// Build the input list according to the CLI:
///
/// - stdin is a tty + `--cmd`/`FUZZY_TUI_DEFAULT_COMMAND` set → spawn
///   the shell command and use its stdout.
/// - stdin is a tty + no command → walk the filesystem (`--walker`).
/// - otherwise → read stdin (newline- or NUL-delimited).
fn read_input_lines(cli: &Cli) -> io::Result<Vec<String>> {
    let stdin_is_tty = io::stdin().is_terminal();
    if stdin_is_tty {
        if let Some(cmd) = cli.cmd.as_deref() {
            return read_command_lines(cmd, cli.read0);
        }
        let opts = parse_walker_flags(&cli.walker)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
        return walk_files(std::path::Path::new(&cli.walker_root), &opts);
    }
    let stdin = io::stdin();
    if cli.read0 {
        read_all_records(stdin.lock(), b'\0')
    } else {
        read_all_lines(stdin.lock())
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct WalkerOpts {
    file: bool,
    dir: bool,
    hidden: bool,
    follow: bool,
}

fn parse_walker_flags(spec: &str) -> Result<WalkerOpts, String> {
    let mut o = WalkerOpts::default();
    for tok in spec.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        match tok {
            "file" => o.file = true,
            "dir" => o.dir = true,
            "hidden" => o.hidden = true,
            "follow" => o.follow = true,
            other => return Err(format!("unknown --walker flag {other:?}")),
        }
    }
    if !o.file && !o.dir {
        return Err("--walker must include at least one of `file` or `dir`".into());
    }
    Ok(o)
}

/// Recursively walk `root` and emit matching entries as relative paths.
/// Errors on individual entries are swallowed (treated as
/// "skip this") so a single permission-denied subdir doesn't kill the
/// whole walk — same way fzf behaves.
fn walk_files(root: &std::path::Path, opts: &WalkerOpts) -> io::Result<Vec<String>> {
    let mut out = Vec::new();
    walk_inner(root, opts, &mut out);
    Ok(out)
}

fn walk_inner(dir: &std::path::Path, opts: &WalkerOpts, out: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if !opts.hidden && name_str.starts_with('.') {
            continue;
        }
        let path = entry.path();
        let meta = if opts.follow {
            std::fs::metadata(&path)
        } else {
            entry.metadata()
        };
        let Ok(meta) = meta else { continue };
        let ft = meta.file_type();
        if ft.is_dir() {
            if opts.dir {
                out.push(path.to_string_lossy().into_owned());
            }
            walk_inner(&path, opts, out);
        } else if ft.is_file() {
            if opts.file {
                out.push(path.to_string_lossy().into_owned());
            }
        } else if ft.is_symlink() && opts.follow {
            // Resolve the target and treat accordingly.
            if let Ok(target_meta) = std::fs::metadata(&path) {
                if target_meta.is_dir() && opts.dir {
                    out.push(path.to_string_lossy().into_owned());
                    walk_inner(&path, opts, out);
                } else if target_meta.is_file() && opts.file {
                    out.push(path.to_string_lossy().into_owned());
                }
            }
        }
    }
}

/// Split a captured stdout buffer into lines. Pulled out as its own
/// function so we can unit-test the trailing-empty-record handling.
fn split_records(stdout: &[u8], null_delim: bool) -> Vec<String> {
    let sep = if null_delim { b'\0' } else { b'\n' };
    let mut lines: Vec<String> = stdout
        .split(|&b| b == sep)
        .map(|chunk| String::from_utf8_lossy(chunk).into_owned())
        .collect();
    if matches!(lines.last(), Some(s) if s.is_empty()) {
        lines.pop();
    }
    lines
}

/// Re-spawn ourselves inside a `tmux display-popup`. Stages stdin to
/// a temp file (the popup can't inherit a piped stdin) and captures
/// stdout to another temp file, then prints it after the popup exits.
fn relaunch_in_tmux_popup(cli: &Cli) -> ExitCode {
    let spec = cli.tmux.as_deref().unwrap_or("center,80%,60%");
    let (width, height) = parse_tmux_size(spec).unwrap_or(("80%".into(), "60%".into()));

    // Temp files for stdin / stdout passthrough.
    let pid = std::process::id();
    let dir = std::env::temp_dir();
    let in_path = dir.join(format!("fuzzy-tui-{pid}.in"));
    let out_path = dir.join(format!("fuzzy-tui-{pid}.out"));

    // Capture stdin into in_path. If stdin is a tty, leave it empty so
    // the inner invocation falls through to --cmd / walker.
    if !io::stdin().is_terminal() {
        match std::fs::File::create(&in_path)
            .and_then(|mut f| io::copy(&mut io::stdin(), &mut f).map(|_| f))
        {
            Ok(_) => {}
            Err(e) => {
                eprintln!("fuzzy-tui: --tmux stdin stage failed: {e}");
                return ExitCode::from(2);
            }
        }
    }
    // Empty out file so we always have something to read after.
    let _ = std::fs::File::create(&out_path);

    // Build the inner command. Strip --tmux from argv and add
    // --no-tmux so the inner invocation runs the picker for real.
    let exe = std::env::current_exe().unwrap_or_else(|_| "fuzzy-tui".into());
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let mut inner_args: Vec<String> = Vec::with_capacity(argv.len() + 1);
    let mut i = 0;
    while i < argv.len() {
        let a = &argv[i];
        if a == "--tmux" {
            // Skip its optional value too if it doesn't start with '-'.
            if argv.get(i + 1).map_or(false, |v| !v.starts_with('-')) {
                i += 1;
            }
        } else if a.starts_with("--tmux=") {
            // bundled value form
        } else {
            inner_args.push(a.clone());
        }
        i += 1;
    }
    inner_args.push("--no-tmux".into());

    let inner_cmd = format!(
        "{} {} < {} > {}",
        sh_quote(&exe.to_string_lossy()),
        inner_args.iter().map(|a| sh_quote(a)).collect::<Vec<_>>().join(" "),
        sh_quote(&in_path.to_string_lossy()),
        sh_quote(&out_path.to_string_lossy()),
    );

    let status = std::process::Command::new("tmux")
        .args(["display-popup", "-E", "-w", &width, "-h", &height, "--",
               "sh", "-c", &inner_cmd])
        .status();

    let exit = match status {
        Ok(s) => s.code().unwrap_or(1) as u8,
        Err(e) => {
            eprintln!("fuzzy-tui: --tmux: tmux invocation failed: {e}");
            return ExitCode::from(2);
        }
    };

    // Replay captured stdout, then clean up.
    if let Ok(body) = std::fs::read(&out_path) {
        let _ = std::io::Write::write_all(&mut io::stdout().lock(), &body);
    }
    let _ = std::fs::remove_file(&in_path);
    let _ = std::fs::remove_file(&out_path);

    ExitCode::from(exit)
}

/// Parse `[POS][,WIDTH,HEIGHT]`. POS is currently informational only.
fn parse_tmux_size(spec: &str) -> Option<(String, String)> {
    let parts: Vec<&str> = spec.split(',').collect();
    match parts.as_slice() {
        [_pos] => Some(("80%".into(), "60%".into())),
        [_pos, w, h] => Some((w.to_string(), h.to_string())),
        _ => None,
    }
}

/// POSIX shell quote (matches the `shell_quote` in tui.rs but lives
/// here to avoid a cross-module dep).
fn sh_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('\'');
    for c in s.chars() {
        if c == '\'' {
            out.push_str("'\\''");
        } else {
            out.push(c);
        }
    }
    out.push('\'');
    out
}

/// Spawn a background thread that reads input incrementally and
/// pushes each line on the returned channel. The TUI drains the
/// channel each tick so items appear as they arrive (matches fzf's
/// streaming behaviour for `find . | fzf` over big trees).
fn spawn_streaming_reader(cli: &Cli) -> std::sync::mpsc::Receiver<String> {
    use std::sync::mpsc;
    let (tx, rx) = mpsc::channel::<String>();
    // Snapshot the bits we need so the closure is 'static.
    let cmd = cli.cmd.clone();
    let read0 = cli.read0;
    let walker_root = cli.walker_root.clone();
    let walker_spec = cli.walker.clone();

    std::thread::spawn(move || {
        let stdin_is_tty = io::stdin().is_terminal();
        if stdin_is_tty {
            if let Some(cmd) = cmd {
                stream_command(&cmd, read0, &tx);
            } else if let Ok(opts) = parse_walker_flags(&walker_spec) {
                stream_walker(std::path::Path::new(&walker_root), &opts, &tx);
            }
        } else {
            stream_stdin(read0, &tx);
        }
    });
    rx
}

fn stream_stdin(null_delim: bool, tx: &std::sync::mpsc::Sender<String>) {
    use std::io::BufRead;
    let stdin = io::stdin();
    let mut reader = stdin.lock();
    if !null_delim {
        for line in reader.lines() {
            let Ok(line) = line else { return };
            if tx.send(line).is_err() {
                return;
            }
        }
        return;
    }
    let mut buf = Vec::new();
    loop {
        buf.clear();
        let n = match reader.read_until(b'\0', &mut buf) {
            Ok(n) => n,
            Err(_) => return,
        };
        if n == 0 {
            return;
        }
        if buf.last() == Some(&b'\0') {
            buf.pop();
        }
        let Ok(s) = String::from_utf8(std::mem::take(&mut buf)) else { return };
        if tx.send(s).is_err() {
            return;
        }
    }
}

fn stream_command(cmd: &str, null_delim: bool, tx: &std::sync::mpsc::Sender<String>) {
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};
    let Ok(mut child) = Command::new("sh")
        .arg("-c")
        .arg(cmd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
    else {
        return;
    };
    let Some(stdout) = child.stdout.take() else { return };
    let mut reader = BufReader::new(stdout);
    if !null_delim {
        for line in reader.lines() {
            let Ok(line) = line else { break };
            if tx.send(line).is_err() {
                break;
            }
        }
    } else {
        let mut buf = Vec::new();
        loop {
            buf.clear();
            let n = match reader.read_until(b'\0', &mut buf) {
                Ok(n) => n,
                Err(_) => break,
            };
            if n == 0 {
                break;
            }
            if buf.last() == Some(&b'\0') {
                buf.pop();
            }
            let Ok(s) = String::from_utf8(std::mem::take(&mut buf)) else { break };
            if tx.send(s).is_err() {
                break;
            }
        }
    }
    let _ = child.wait();
}

fn stream_walker(
    root: &std::path::Path,
    opts: &WalkerOpts,
    tx: &std::sync::mpsc::Sender<String>,
) {
    walk_stream_inner(root, opts, tx);
}

fn walk_stream_inner(
    dir: &std::path::Path,
    opts: &WalkerOpts,
    tx: &std::sync::mpsc::Sender<String>,
) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if !opts.hidden && name_str.starts_with('.') {
            continue;
        }
        let path = entry.path();
        let meta = if opts.follow {
            std::fs::metadata(&path)
        } else {
            entry.metadata()
        };
        let Ok(meta) = meta else { continue };
        let ft = meta.file_type();
        if ft.is_dir() {
            if opts.dir && tx.send(path.to_string_lossy().into_owned()).is_err() {
                return;
            }
            walk_stream_inner(&path, opts, tx);
        } else if ft.is_file() {
            if opts.file && tx.send(path.to_string_lossy().into_owned()).is_err() {
                return;
            }
        } else if ft.is_symlink() && opts.follow {
            if let Ok(target_meta) = std::fs::metadata(&path) {
                if target_meta.is_dir() && opts.dir {
                    let _ = tx.send(path.to_string_lossy().into_owned());
                    walk_stream_inner(&path, opts, tx);
                } else if target_meta.is_file() && opts.file {
                    let _ = tx.send(path.to_string_lossy().into_owned());
                }
            }
        }
    }
}

/// Spawn `sh -c CMD`, capture its stdout, split by `\n` (or `\0` when
/// `null_delim` is set). Stderr is inherited so users see the
/// command's diagnostics.
fn read_command_lines(cmd: &str, null_delim: bool) -> io::Result<Vec<String>> {
    use std::process::{Command, Stdio};
    let out = Command::new("sh")
        .arg("-c")
        .arg(cmd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .output()?;
    Ok(split_records(&out.stdout, null_delim))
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

/// Parse `--expect KEY,KEY,...` into a list of normalised Keys.
fn parse_expect(spec: Option<&str>) -> Result<Vec<keymap::Key>, String> {
    let Some(spec) = spec else { return Ok(Vec::new()) };
    let mut out = Vec::new();
    for k in spec.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        out.push(keymap::parse_key(k).ok_or_else(|| format!("unknown key {k:?}"))?);
    }
    Ok(out)
}

/// Combine repeated `--bind` flags (and the history defaults when
/// `with_history` is true) into a single (Key → actions) map.
/// Later entries overwrite earlier ones for the same key, so user
/// `--bind` always wins over the history defaults.
fn build_bindings(
    specs: &[String],
    with_history: bool,
) -> Result<Vec<(keymap::Key, Vec<keymap::KeyAction>)>, String> {
    use keymap::KeyAction;
    let mut out: Vec<(keymap::Key, Vec<keymap::KeyAction>)> = Vec::new();
    if with_history {
        // Match fzf: when --history is set, ctrl-p / ctrl-n become
        // history navigation (overriding the default cursor moves).
        let prev = keymap::parse_key("ctrl-p").unwrap();
        let next = keymap::parse_key("ctrl-n").unwrap();
        out.push((prev, vec![KeyAction::PreviousHistory]));
        out.push((next, vec![KeyAction::NextHistory]));
    }
    for spec in specs {
        for (k, acts) in keymap::parse_bind_spec(spec)? {
            out.retain(|(prev, _)| *prev != k);
            out.push((k, acts));
        }
    }
    Ok(out)
}

/// Append `query` to `path`, capping total entries at `max`.
/// Best-effort — IO errors are swallowed by the caller.
fn append_history(path: &str, query: &str, max: usize) -> io::Result<()> {
    let prior: Vec<String> = std::fs::read_to_string(path)
        .ok()
        .map(|s| s.lines().filter(|l| !l.is_empty()).map(String::from).collect())
        .unwrap_or_default();
    // Dedupe against the last entry — typing the same query twice
    // shouldn't bloat the file.
    if prior.last().map(String::as_str) == Some(query) {
        return Ok(());
    }
    let mut new_history = prior;
    new_history.push(query.to_string());
    if new_history.len() > max {
        let drop = new_history.len() - max;
        new_history.drain(0..drop);
    }
    let body = new_history.join("\n") + "\n";
    std::fs::write(path, body)
}

/// Parse a `--margin` / `--padding` spec: `T`, `T,LR`, or `T,R,B,L`.
/// Returns `(top, right, bottom, left)` in rows/cols.
fn parse_insets(spec: &str) -> Result<tui::Insets, String> {
    let parts: Vec<u16> = spec
        .split(',')
        .map(|p| p.trim().parse::<u16>().map_err(|e| format!("invalid inset {p:?}: {e}")))
        .collect::<Result<_, _>>()?;
    Ok(match parts.len() {
        1 => tui::Insets { top: parts[0], right: parts[0], bottom: parts[0], left: parts[0] },
        2 => tui::Insets { top: parts[0], right: parts[1], bottom: parts[0], left: parts[1] },
        4 => tui::Insets { top: parts[0], right: parts[1], bottom: parts[2], left: parts[3] },
        n => return Err(format!("expected 1, 2, or 4 values, got {n}")),
    })
}

/// Derive (Delimiter, Vec<Range>) from the CLI flags, exiting 2 with
/// a clear message on parse failure.
fn parse_field_options(cli: &Cli) -> Result<(Delimiter, Vec<Range>), String> {
    let delimiter = match cli.delimiter.as_deref() {
        Some(s) => Delimiter::from_user(s)?,
        None => Delimiter::default(),
    };
    let nth = match cli.nth.as_deref() {
        Some(s) => parse_ranges(s)?,
        None => Vec::new(),
    };
    Ok((delimiter, nth))
}

/// Build a `Cli` from process args, with the contents of
/// `FUZZY_TUI_DEFAULT_OPTS` injected first so they act as defaults
/// that real CLI flags can override.
fn parse_cli() -> Cli {
    let mut argv: Vec<String> = std::env::args().collect();
    if let Ok(defaults) = std::env::var("FUZZY_TUI_DEFAULT_OPTS") {
        let parsed = shell_split(&defaults);
        // Insert after argv[0] so clap sees `<bin> <defaults...> <real args...>`.
        // Real args come last, which means clap's "last wins" for
        // single-value options does the right thing.
        let mut new_argv = Vec::with_capacity(argv.len() + parsed.len());
        new_argv.push(argv.remove(0));
        new_argv.extend(parsed);
        new_argv.extend(argv);
        return Cli::parse_from(new_argv);
    }
    Cli::parse()
}

/// Split a string into shell-style words. Honours single + double
/// quoting and backslash escapes; doesn't try to do variable expansion
/// (matches fzf's behaviour for FZF_DEFAULT_OPTS).
fn shell_split(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut chars = s.chars().peekable();
    let mut started = false;
    while let Some(c) = chars.next() {
        match c {
            '\\' if !in_single => {
                if let Some(next) = chars.next() {
                    cur.push(next);
                    started = true;
                }
            }
            '\'' if !in_double => {
                in_single = !in_single;
                started = true;
            }
            '"' if !in_single => {
                in_double = !in_double;
                started = true;
            }
            c if c.is_whitespace() && !in_single && !in_double => {
                if started {
                    out.push(std::mem::take(&mut cur));
                    started = false;
                }
            }
            c => {
                cur.push(c);
                started = true;
            }
        }
    }
    if started {
        out.push(cur);
    }
    out
}

#[cfg(test)]
mod cli_tests {
    use super::{read_command_lines, shell_split, split_records};
    #[test]
    fn shell_split_basic() {
        assert_eq!(shell_split("--foo bar --baz"), vec!["--foo", "bar", "--baz"]);
        assert_eq!(shell_split(""), Vec::<String>::new());
    }
    #[test]
    fn split_records_drops_trailing_terminator() {
        assert_eq!(split_records(b"a\nb\nc\n", false), vec!["a", "b", "c"]);
        assert_eq!(split_records(b"a\nb\nc", false), vec!["a", "b", "c"]);
        assert_eq!(split_records(b"", false), Vec::<String>::new());
        assert_eq!(split_records(b"x\0y\0", true), vec!["x", "y"]);
    }

    #[test]
    fn read_command_lines_runs_shell() {
        let v = read_command_lines("printf 'a\\nb\\nc\\n'", false).unwrap();
        assert_eq!(v, vec!["a", "b", "c"]);
    }

    #[test]
    fn history_appends_dedupes_and_trims() {
        // Use a unique tempfile per run to keep tests independent.
        let dir = std::env::temp_dir();
        let path = dir.join(format!(
            "fuzzy-tui-history-test-{}-{}.txt",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .subsec_nanos()
        ));
        let _ = std::fs::remove_file(&path);
        let p = path.to_string_lossy().into_owned();

        super::append_history(&p, "alpha", 100).unwrap();
        super::append_history(&p, "beta", 100).unwrap();
        super::append_history(&p, "gamma", 100).unwrap();

        let body = std::fs::read_to_string(&p).unwrap();
        assert_eq!(body, "alpha\nbeta\ngamma\n");

        // Dedupe against the last entry.
        super::append_history(&p, "gamma", 100).unwrap();
        let body = std::fs::read_to_string(&p).unwrap();
        assert_eq!(body, "alpha\nbeta\ngamma\n", "duplicate ignored");

        // Trim to size.
        super::append_history(&p, "delta", 100).unwrap();
        super::append_history(&p, "epsilon", 3).unwrap(); // cap to 3
        let body = std::fs::read_to_string(&p).unwrap();
        assert_eq!(body, "gamma\ndelta\nepsilon\n", "trimmed to last 3");

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn parse_walker_flags_basic() {
        let o = super::parse_walker_flags("file,hidden,follow").unwrap();
        assert!(o.file && o.hidden && o.follow);
        assert!(!o.dir);
        assert!(super::parse_walker_flags("dir").unwrap().dir);
        assert!(super::parse_walker_flags("").is_err()); // no file/dir
        assert!(super::parse_walker_flags("hidden").is_err());
        assert!(super::parse_walker_flags("nonsense").is_err());
    }

    #[test]
    fn walk_files_finds_entries() {
        // Walk our own crate dir; should find at least Cargo.toml.
        let opts = super::WalkerOpts {
            file: true, dir: false, hidden: false, follow: true,
        };
        let v = super::walk_files(std::path::Path::new("."), &opts).unwrap();
        assert!(v.iter().any(|p| p.ends_with("Cargo.toml")), "got {v:?}");
    }

    /// Build a temp scratch dir with a known shape so we can pin
    /// hidden / dir / file behavior precisely.
    fn build_walker_fixture() -> std::path::PathBuf {
        let root = std::env::temp_dir().join(format!(
            "fuzzy-tui-walker-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::create_dir_all(root.join(".hidden_dir")).unwrap();
        std::fs::write(root.join("a.txt"), b"").unwrap();
        std::fs::write(root.join("sub/b.txt"), b"").unwrap();
        std::fs::write(root.join(".hidden_file"), b"").unwrap();
        root
    }

    #[test]
    fn walker_default_skips_hidden() {
        let root = build_walker_fixture();
        let opts = super::WalkerOpts { file: true, dir: false, hidden: false, follow: false };
        let v = super::walk_files(&root, &opts).unwrap();
        assert!(v.iter().any(|p| p.ends_with("a.txt")));
        assert!(v.iter().any(|p| p.ends_with("b.txt")));
        assert!(!v.iter().any(|p| p.contains(".hidden")), "got {v:?}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn walker_hidden_includes_dotfiles() {
        let root = build_walker_fixture();
        let opts = super::WalkerOpts { file: true, dir: false, hidden: true, follow: false };
        let v = super::walk_files(&root, &opts).unwrap();
        assert!(v.iter().any(|p| p.ends_with(".hidden_file")), "got {v:?}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn walker_dir_only_emits_directories() {
        let root = build_walker_fixture();
        let opts = super::WalkerOpts { file: false, dir: true, hidden: false, follow: false };
        let v = super::walk_files(&root, &opts).unwrap();
        assert!(v.iter().any(|p| p.ends_with("/sub")), "got {v:?}");
        // No regular files emitted.
        assert!(!v.iter().any(|p| p.ends_with("a.txt")));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn walker_file_and_dir_combined() {
        let root = build_walker_fixture();
        let opts = super::WalkerOpts { file: true, dir: true, hidden: false, follow: false };
        let v = super::walk_files(&root, &opts).unwrap();
        assert!(v.iter().any(|p| p.ends_with("/sub")));
        assert!(v.iter().any(|p| p.ends_with("a.txt")));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn shell_split_quotes_and_escapes() {
        assert_eq!(
            shell_split(r#"--prompt "hello world" --header foo\ bar"#),
            vec!["--prompt", "hello world", "--header", "foo bar"]
        );
        assert_eq!(
            shell_split("'a b c' \"d e\""),
            vec!["a b c", "d e"]
        );
    }
}

fn run_interactive(cli: &Cli) -> ExitCode {
    let (delimiter, nth) = match parse_field_options(cli) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("fuzzy-tui: {e}");
            return ExitCode::from(2);
        }
    };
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
        delimiter,
        nth,
        phony: cli.phony,
    };

    // For --select-1 / --exit-0 / --sync / --tac we need the full
    // input before we can decide / reverse. Otherwise stream.
    let must_slurp = cli.select_1 || cli.exit_0 || cli.sync || cli.tac;
    let (initial_inputs, input_rx) = if must_slurp {
        let mut v = match read_input_lines(cli) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("fuzzy-tui: failed to read input: {e}");
                return ExitCode::from(2);
            }
        };
        if cli.tac {
            v.reverse();
        }
        (v, None)
    } else {
        // Stream: kick off a reader thread, hand the receiver to TUI.
        let rx = spawn_streaming_reader(cli);
        (Vec::new(), Some(rx))
    };
    let inputs = initial_inputs;
    let separator: u8 = if cli.print0 { b'\0' } else { b'\n' };
    let initial_query = cli.query.clone().unwrap_or_default();

    // Load persistent history (if any). Errors are non-fatal — a
    // missing file just means an empty initial history.
    let history = cli
        .history
        .as_deref()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .map(|s| {
            s.lines()
                .filter(|l| !l.is_empty())
                .map(|l| l.to_string())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    // --select-1 / --exit-0 short-circuit before launching the TUI.
    if cli.select_1 || cli.exit_0 {
        let probe = Matcher::new(&initial_query, opts.clone());
        let hits = probe.scan_par(&inputs);
        if cli.exit_0 && hits.is_empty() {
            return ExitCode::SUCCESS;
        }
        if cli.select_1 && hits.len() == 1 {
            return print_selection(
                &[inputs[hits[0].0].clone()],
                &initial_query,
                cli.print_query,
                separator,
            );
        }
    }

    // --with-nth uses the same delimiter as --nth.
    let with_nth: Vec<Range> = match cli.with_nth.as_deref() {
        Some(s) => match parse_ranges(s) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("fuzzy-tui: --with-nth: {e}");
                return ExitCode::from(2);
            }
        },
        None => Vec::new(),
    };
    let with_nth_delim = opts.delimiter.clone();

    // --margin / --padding parsers, with clear error messages.
    let margin = match cli.margin.as_deref().map(parse_insets).transpose() {
        Ok(v) => v.unwrap_or_default(),
        Err(e) => {
            eprintln!("fuzzy-tui: --margin: {e}");
            return ExitCode::from(2);
        }
    };
    let padding = match cli.padding.as_deref().map(parse_insets).transpose() {
        Ok(v) => v.unwrap_or_default(),
        Err(e) => {
            eprintln!("fuzzy-tui: --padding: {e}");
            return ExitCode::from(2);
        }
    };

    let outcome = tui::run(
        inputs,
        tui::InteractiveOptions {
            matcher_opts: opts,
            initial_query,
            scheme: cli.scheme.into(),
            multi: cli.multi,
            prompt: cli.prompt.clone(),
            header_lines: cli
                .header
                .as_deref()
                .map(|h| h.split('\n').map(|s| s.to_string()).collect())
                .unwrap_or_default(),
            reverse: cli.reverse,
            height: cli.height.max(4),
            cycle: cli.cycle,
            theme: parse_theme(cli.color.as_deref()),
            ansi: cli.ansi,
            info: if cli.no_info { tui::InfoMode::Hidden } else { cli.info.into() },
            with_nth,
            with_nth_delim,
            margin,
            padding,
            border: cli.border.into(),
            border_label: cli.border_label.clone().unwrap_or_default(),
            gap: cli.gap,
            ellipsis: cli.ellipsis.clone(),
            highlight_line: cli.highlight_line,
            no_bold: cli.no_bold,
            no_unicode: cli.no_unicode,
            tabstop: cli.tabstop.max(1),
            mouse: !cli.no_mouse,
            bindings: match build_bindings(&cli.bind, cli.history.is_some()) {
                Ok(v) => v,
                Err(e) => {
                    eprintln!("fuzzy-tui: --bind: {e}");
                    return ExitCode::from(2);
                }
            },
            expect_keys: match parse_expect(cli.expect.as_deref()) {
                Ok(v) => v,
                Err(e) => {
                    eprintln!("fuzzy-tui: --expect: {e}");
                    return ExitCode::from(2);
                }
            },
            preview_cmd: cli.preview.clone(),
            preview_window: match tui::PreviewWindow::parse(&cli.preview_window) {
                Ok(v) => v,
                Err(e) => {
                    eprintln!("fuzzy-tui: --preview-window: {e}");
                    return ExitCode::from(2);
                }
            },
            history,
            input_rx,
            search_disabled: cli.disabled,
            sort_disabled: cli.no_sort,
            track_cursor: cli.track,
            set_title: !cli.no_title,
        },
    );
    // After the TUI exits, append the final query to the history
    // file (if configured). Dedupes against the last entry; trims to
    // --history-size from the front.
    let final_query = match &outcome {
        Ok(tui::Outcome::Selected { query, .. }) | Ok(tui::Outcome::Cancelled { query }) => {
            Some(query.clone())
        }
        Err(_) => None,
    };
    if let (Some(path), Some(q)) = (cli.history.as_deref(), final_query) {
        if !q.is_empty() {
            let _ = append_history(path, &q, cli.history_size);
        }
    }

    match outcome {
        Ok(tui::Outcome::Selected { lines, query, expect_key }) => {
            // --expect: emit the key name on the *very first* line so
            // shells can branch on it. An empty key (Enter triggered)
            // still emits a blank first line so positions line up.
            if let Some(name) = expect_key {
                let stdout = io::stdout();
                let mut out = stdout.lock();
                let _ = out.write_all(name.as_bytes());
                let _ = out.write_all(&[separator]);
            }
            print_selection(&lines, &query, cli.print_query, separator)
        }
        Ok(tui::Outcome::Cancelled { query }) => {
            // Honour --print-query even on cancel, matching fzf.
            if cli.print_query {
                let stdout = io::stdout();
                let mut out = stdout.lock();
                let _ = out.write_all(query.as_bytes());
                let _ = out.write_all(&[separator]);
            }
            ExitCode::from(130)
        }
        Err(e) => {
            eprintln!("fuzzy-tui: tui error: {e}");
            ExitCode::from(2)
        }
    }
}

/// Parse `--color [preset[,key:val,...]]` into a `Theme`. The first
/// token is treated as a preset if it matches one; remaining tokens
/// (and *all* tokens of the override form `key:val`) are applied on
/// top.
fn parse_theme(spec: Option<&str>) -> tui::Theme {
    let Some(spec) = spec else {
        return tui::Theme::DARK;
    };
    let mut tokens = spec.split(',').map(|t| t.trim()).filter(|t| !t.is_empty());
    let mut theme = match tokens.clone().next().unwrap_or("") {
        "dark" => {
            tokens.next();
            tui::Theme::DARK
        }
        "light" => {
            tokens.next();
            tui::Theme::LIGHT
        }
        "no-color" | "bw" => {
            tokens.next();
            tui::Theme::NO_COLOR
        }
        _ => tui::Theme::DARK,
    };
    let rest: Vec<String> = tokens.map(|s| s.to_string()).collect();
    if !rest.is_empty() {
        theme = theme.apply_overrides(&rest.join(","));
    }
    theme
}

fn print_selection(
    lines: &[String],
    query: &str,
    print_query: bool,
    separator: u8,
) -> ExitCode {
    let stdout = io::stdout();
    let mut out = stdout.lock();
    if print_query {
        let _ = out.write_all(query.as_bytes());
        let _ = out.write_all(&[separator]);
    }
    for line in lines {
        let _ = out.write_all(line.as_bytes());
        let _ = out.write_all(&[separator]);
    }
    if lines.is_empty() && !print_query {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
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
