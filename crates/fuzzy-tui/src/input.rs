//! Reading input lines for the matcher.
//!
//! The matcher takes `&[&str]` (or `&[String]`); this module is the
//! glue that gets us there from one of three sources:
//!
//! - tty stdin + `--cmd CMD` → spawn `sh -c CMD`, capture stdout.
//! - tty stdin + no command  → walk the filesystem (`walk_files`).
//! - non-tty stdin          → read stdin (newline- or NUL-delimited).
//!
//! The synchronous entry points (`read_input_buffer`,
//! `read_input_lines`) slurp their source into memory before
//! returning. The streaming entry point (`spawn_streaming_reader`)
//! forks a worker thread that pushes lines onto an mpsc channel as
//! they arrive — used by interactive mode so the TUI can show
//! results before the producer finishes.
//!
//! All functions take primitive parameters rather than borrowing
//! a `Cli` so this module stays independent of the binary's CLI shape.

use std::io::{self, BufRead, IsTerminal, Read};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;

// ---------------------------------------------------------------------------
// Synchronous reads
// ---------------------------------------------------------------------------

/// Read the entire input as one byte buffer. Used by the `--filter`
/// path to feed scan_par with zero-copy `&str` slices.
pub fn read_input_buffer(
    cmd: Option<&str>,
    walker_spec: &str,
    walker_root: &str,
) -> io::Result<Vec<u8>> {
    if io::stdin().is_terminal() {
        if let Some(cmd) = cmd {
            return read_command_bytes(cmd);
        }
        let opts = parse_walker_flags(walker_spec)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
        let lines = walk_files(Path::new(walker_root), &opts)?;
        // Walker returns owned Strings; concat with newlines so the
        // splitter sees them as records. Cost: one big alloc instead
        // of N tiny ones.
        return Ok(lines.join("\n").into_bytes());
    }
    let mut buf = Vec::new();
    io::stdin().read_to_end(&mut buf)?;
    Ok(buf)
}

/// Build a `Vec<String>` view of the input. Used by the interactive
/// path for the must-slurp cases (`--select-1`, `--exit-0`, `--sync`,
/// `--tac`).
pub fn read_input_lines(
    cmd: Option<&str>,
    read0: bool,
    walker_spec: &str,
    walker_root: &str,
) -> io::Result<Vec<String>> {
    if io::stdin().is_terminal() {
        if let Some(cmd) = cmd {
            return read_command_lines(cmd, read0);
        }
        let opts = parse_walker_flags(walker_spec)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
        return walk_files(Path::new(walker_root), &opts);
    }
    let stdin = io::stdin();
    if read0 {
        read_all_records(stdin.lock(), b'\0')
    } else {
        read_all_lines(stdin.lock())
    }
}

/// Spawn `sh -c CMD`, capture its stdout, return as raw bytes.
pub fn read_command_bytes(cmd: &str) -> io::Result<Vec<u8>> {
    let out = Command::new("sh")
        .arg("-c")
        .arg(cmd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .output()?;
    Ok(out.stdout)
}

/// Spawn `sh -c CMD`, capture stdout, split into records.
pub fn read_command_lines(cmd: &str, null_delim: bool) -> io::Result<Vec<String>> {
    let out = Command::new("sh")
        .arg("-c")
        .arg(cmd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .output()?;
    Ok(split_records(&out.stdout, null_delim))
}

/// Split a UTF-8 buffer into borrowed line slices. Validates UTF-8
/// once for the whole buffer; per-line slicing is then zero-copy.
/// Drops the trailing empty record produced by an EOF terminator.
pub fn buffer_to_lines<'a>(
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

/// Split a captured stdout buffer into lines. Pulled out of
/// `read_command_lines` so the trailing-empty-record handling is
/// unit-testable.
pub fn split_records(stdout: &[u8], null_delim: bool) -> Vec<String> {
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

pub fn read_all_lines<R: BufRead>(reader: R) -> io::Result<Vec<String>> {
    let mut out = Vec::new();
    for line in reader.lines() {
        out.push(line?);
    }
    Ok(out)
}

pub fn read_all_records<R: BufRead>(mut reader: R, sep: u8) -> io::Result<Vec<String>> {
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

// ---------------------------------------------------------------------------
// Walker
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, Default)]
pub struct WalkerOpts {
    pub file: bool,
    pub dir: bool,
    pub hidden: bool,
    pub follow: bool,
}

pub fn parse_walker_flags(spec: &str) -> Result<WalkerOpts, String> {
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

/// Recursively walk `root` and emit matching entries as paths.
/// Errors on individual entries are swallowed (treated as
/// "skip this") so a single permission-denied subdir doesn't kill the
/// whole walk — same way fzf behaves.
pub fn walk_files(root: &Path, opts: &WalkerOpts) -> io::Result<Vec<String>> {
    let mut out = Vec::new();
    walk_inner(root, opts, &mut out);
    Ok(out)
}

fn walk_inner(dir: &Path, opts: &WalkerOpts, out: &mut Vec<String>) {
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

// ---------------------------------------------------------------------------
// Streaming reader (for interactive mode)
// ---------------------------------------------------------------------------

/// Spawn a background thread that reads input incrementally and
/// pushes each line on the returned channel. The TUI drains the
/// channel each tick so items appear as they arrive (matches fzf's
/// streaming behaviour for `find . | fzf` over big trees).
pub fn spawn_streaming_reader(
    cmd: Option<String>,
    read0: bool,
    walker_spec: String,
    walker_root: String,
) -> mpsc::Receiver<String> {
    let (tx, rx) = mpsc::channel::<String>();
    thread::spawn(move || {
        if io::stdin().is_terminal() {
            if let Some(cmd) = cmd {
                stream_command(&cmd, read0, &tx);
            } else if let Ok(opts) = parse_walker_flags(&walker_spec) {
                stream_walker(Path::new(&walker_root), &opts, &tx);
            }
        } else {
            stream_stdin(read0, &tx);
        }
    });
    rx
}

fn stream_stdin(null_delim: bool, tx: &mpsc::Sender<String>) {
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

fn stream_command(cmd: &str, null_delim: bool, tx: &mpsc::Sender<String>) {
    use std::io::BufReader;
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

fn stream_walker(root: &Path, opts: &WalkerOpts, tx: &mpsc::Sender<String>) {
    walk_stream_inner(root, opts, tx);
}

fn walk_stream_inner(dir: &Path, opts: &WalkerOpts, tx: &mpsc::Sender<String>) {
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

#[cfg(test)]
mod tests {
    use super::*;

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
    fn parse_walker_flags_basic() {
        let o = parse_walker_flags("file,hidden,follow").unwrap();
        assert!(o.file && o.hidden && o.follow);
        assert!(!o.dir);
        assert!(parse_walker_flags("dir").unwrap().dir);
        assert!(parse_walker_flags("").is_err()); // no file/dir
        assert!(parse_walker_flags("hidden").is_err());
        assert!(parse_walker_flags("nonsense").is_err());
    }

    #[test]
    fn walk_files_finds_entries() {
        let opts = WalkerOpts { file: true, dir: false, hidden: false, follow: true };
        let v = walk_files(Path::new("."), &opts).unwrap();
        assert!(v.iter().any(|p| p.ends_with("Cargo.toml")), "got {v:?}");
    }

    fn build_walker_fixture() -> std::path::PathBuf {
        let root = std::env::temp_dir().join(format!(
            "fuzzy-tui-walker-input-test-{}-{}",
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
        let opts = WalkerOpts { file: true, dir: false, hidden: false, follow: false };
        let v = walk_files(&root, &opts).unwrap();
        assert!(v.iter().any(|p| p.ends_with("a.txt")));
        assert!(v.iter().any(|p| p.ends_with("b.txt")));
        assert!(!v.iter().any(|p| p.contains(".hidden")), "got {v:?}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn walker_hidden_includes_dotfiles() {
        let root = build_walker_fixture();
        let opts = WalkerOpts { file: true, dir: false, hidden: true, follow: false };
        let v = walk_files(&root, &opts).unwrap();
        assert!(v.iter().any(|p| p.ends_with(".hidden_file")), "got {v:?}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn walker_dir_only_emits_directories() {
        let root = build_walker_fixture();
        let opts = WalkerOpts { file: false, dir: true, hidden: false, follow: false };
        let v = walk_files(&root, &opts).unwrap();
        assert!(v.iter().any(|p| p.ends_with("/sub")), "got {v:?}");
        assert!(!v.iter().any(|p| p.ends_with("a.txt")));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn walker_file_and_dir_combined() {
        let root = build_walker_fixture();
        let opts = WalkerOpts { file: true, dir: true, hidden: false, follow: false };
        let v = walk_files(&root, &opts).unwrap();
        assert!(v.iter().any(|p| p.ends_with("/sub")));
        assert!(v.iter().any(|p| p.ends_with("a.txt")));
        let _ = std::fs::remove_dir_all(&root);
    }
}
