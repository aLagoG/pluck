//! `--tmux` popup relaunch.
//!
//! When `$TMUX` is set and `--tmux` is passed, we re-spawn ourselves
//! inside `tmux display-popup -E` so the picker runs in a popup
//! window instead of taking over the current pane. Stdin and stdout
//! are stitched through temp files since the popup can't inherit a
//! piped stdin.

use std::io::{self, IsTerminal, Write};
use std::process::{Command, ExitCode};

/// Re-spawn ourselves inside a `tmux display-popup`. Stages stdin to
/// a temp file (the popup can't inherit a piped stdin) and captures
/// stdout to another temp file, then prints it after the popup exits.
///
/// **Security:** uses `tempfile::NamedTempFile`, which creates each
/// file with `O_EXCL` + mode 0600 in the OS temp dir, then deletes
/// it on drop. Earlier versions used predictable `/tmp/fuzzy-tui-{pid}.in`
/// paths created via `File::create` (no `O_EXCL`), which let any
/// local user pre-create the path as a symlink to a target the user
/// could write to and have the user's stdin clobber it. The drop-on-
/// scope-exit also fixes the cleanup leak when tmux invocation fails.
pub fn relaunch_in_tmux_popup(spec: Option<&str>) -> ExitCode {
    let spec = spec.unwrap_or("center,80%,60%");
    let (width, height) = parse_tmux_size(spec).unwrap_or(("80%".into(), "60%".into()));

    // Atomically create both files (O_EXCL + 0600). They auto-delete
    // when their `NamedTempFile` is dropped — which happens on every
    // exit path from this function, including early returns on error.
    let in_file = match make_tempfile(".in") {
        Ok(f) => f,
        Err(code) => return code,
    };
    let out_file = match make_tempfile(".out") {
        Ok(f) => f,
        Err(code) => return code,
    };

    // Capture stdin into in_file. If stdin is a tty, leave it empty
    // so the inner invocation falls through to --cmd / walker.
    if !io::stdin().is_terminal() {
        let mut handle = in_file.reopen().unwrap_or_else(|_| {
            // Fall back to opening the path directly if reopen() fails;
            // the file's permissions still keep us safe.
            std::fs::OpenOptions::new()
                .write(true)
                .open(in_file.path())
                .expect("opening just-created tempfile cannot fail")
        });
        if let Err(e) = io::copy(&mut io::stdin(), &mut handle) {
            eprintln!("fuzzy-tui: --tmux stdin stage failed: {e}");
            return ExitCode::from(2);
        }
    }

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
            // bundled value form — drop entirely
        } else {
            inner_args.push(a.clone());
        }
        i += 1;
    }
    inner_args.push("--no-tmux".into());

    let inner_cmd = format!(
        "{} {} < {} > {}",
        sh_quote(&exe.to_string_lossy()),
        inner_args
            .iter()
            .map(|a| sh_quote(a))
            .collect::<Vec<_>>()
            .join(" "),
        sh_quote(&in_file.path().to_string_lossy()),
        sh_quote(&out_file.path().to_string_lossy()),
    );

    let status = Command::new("tmux")
        .args([
            "display-popup", "-E", "-w", &width, "-h", &height,
            "--", "sh", "-c", &inner_cmd,
        ])
        .status();

    let exit = match status {
        Ok(s) => s.code().unwrap_or(1) as u8,
        Err(e) => {
            eprintln!("fuzzy-tui: --tmux: tmux invocation failed: {e}");
            return ExitCode::from(2);
        }
    };

    if let Ok(body) = std::fs::read(out_file.path()) {
        let _ = io::stdout().lock().write_all(&body);
    }
    // Tempfiles delete themselves when `in_file` and `out_file` go
    // out of scope here.

    ExitCode::from(exit)
}

/// Atomically create a tempfile (O_EXCL + 0600) named
/// `fuzzy-tui-XXXX<suffix>` in the OS temp dir. On failure, prints a
/// stderr error and returns the exit code the caller should propagate.
fn make_tempfile(suffix: &str) -> Result<tempfile::NamedTempFile, ExitCode> {
    tempfile::Builder::new()
        .prefix("fuzzy-tui-")
        .suffix(suffix)
        .tempfile()
        .map_err(|e| {
            eprintln!("fuzzy-tui: --tmux: tempfile create failed: {e}");
            ExitCode::from(2)
        })
}

/// Parse `[POS][,WIDTH,HEIGHT]`. POS is currently informational only.
pub fn parse_tmux_size(spec: &str) -> Option<(String, String)> {
    let parts: Vec<&str> = spec.split(',').collect();
    match parts.as_slice() {
        [_pos] => Some(("80%".into(), "60%".into())),
        [_pos, w, h] => Some((w.to_string(), h.to_string())),
        _ => None,
    }
}

/// POSIX shell quote — `'foo'`, with embedded single quotes escaped
/// as `'\''`. Used by both `--tmux` (here) and the preview pane (in
/// `tui::preview`); they were previously copy-pasted, this is the
/// shared definition.
pub fn sh_quote(s: &str) -> String {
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
