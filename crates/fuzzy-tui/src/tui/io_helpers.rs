//! Low-level terminal I/O plumbing — stuff that has to happen
//! before the TUI's render loop spins up and after it exits.
//!
//! - `open_tty_writer` opens `/dev/tty` so we can send escape codes
//!   regardless of where stdout points.
//! - `compute_top` is the "where does our pane start" calculation,
//!   recomputed on resize.
//! - RAII guards (`RawGuard`, `MouseGuard`, `TitleGuard`) install
//!   their respective terminal modes on entry and undo them on drop.
//! - `cleanup` wipes the rows we used so the user's prior shell
//!   output isn't visually littered.

use std::io::{self, Write};

use crossterm::{
    cursor,
    event::{DisableMouseCapture, EnableMouseCapture},
    style::Print,
    terminal::{self, Clear, ClearType},
    ExecutableCommand, QueueableCommand,
};

/// Open a writable handle to the controlling TTY. We avoid stdout
/// because the user pipes input in on stdin, and we want the result
/// of the selection on stdout.
pub(super) fn open_tty_writer() -> io::Result<std::fs::File> {
    std::fs::OpenOptions::new()
        .write(true)
        .read(true)
        .open("/dev/tty")
}

/// Top row of the TUI pane (so it sits flush against the bottom of
/// the terminal). Recomputed on resize so the pane stays anchored.
pub(super) fn compute_top(height: u16) -> io::Result<u16> {
    let (_, rows) = terminal::size()?;
    Ok(rows.saturating_sub(height))
}

/// Wipe `height` rows starting at `top`, leave the cursor visible at
/// `(0, top)`. Called both on normal exit and when the user resizes.
pub(super) fn cleanup<W: Write>(out: &mut W, top: u16, height: u16) -> io::Result<()> {
    for row in 0..height {
        out.queue(cursor::MoveTo(0, top + row))?;
        out.queue(Clear(ClearType::CurrentLine))?;
    }
    out.queue(cursor::MoveTo(0, top))?;
    out.queue(cursor::Show)?;
    out.flush()
}

/// RAII wrapper that puts the terminal into raw mode and restores it
/// on drop, even if a panic propagates through the loop.
pub(super) struct RawGuard;

impl RawGuard {
    pub(super) fn enter() -> io::Result<Self> {
        terminal::enable_raw_mode()?;
        Ok(Self)
    }
}

impl Drop for RawGuard {
    fn drop(&mut self) {
        let _ = terminal::disable_raw_mode();
    }
}

/// RAII wrapper for the terminal window title (OSC 0). On enter we
/// set the title to `name`; on drop we clear it. There's no portable
/// way to query and restore the prior title, so "clear" is the best
/// we can do — most terminals will fall back to their default
/// (e.g. the shell process name).
pub(super) struct TitleGuard;

impl TitleGuard {
    pub(super) fn set<W: Write>(out: &mut W, name: &str) -> io::Result<Self> {
        write!(out, "\x1b]0;{name}\x07")?;
        out.flush()?;
        Ok(Self)
    }
}

impl Drop for TitleGuard {
    fn drop(&mut self) {
        let _ = std::io::stderr().write_all(b"\x1b]0;\x07");
    }
}

/// RAII wrapper for mouse capture. Disable on drop so the terminal
/// stops swallowing pointer events when we exit.
pub(super) struct MouseGuard;

impl MouseGuard {
    pub(super) fn enter<W: Write>(out: &mut W) -> io::Result<Self> {
        out.execute(EnableMouseCapture)?;
        Ok(Self)
    }
}

impl Drop for MouseGuard {
    fn drop(&mut self) {
        // Best effort — write directly to stderr so we don't depend
        // on the original handle still being open.
        let _ = std::io::stderr().execute(DisableMouseCapture);
    }
}

/// Tear down the TUI's terminal customisations, raise SIGTSTP so the
/// kernel suspends us, and rebuild the customisations on resume.
/// Mirrors what most readline programs do for Ctrl-Z.
pub(super) fn suspend_to_shell<W: Write>(
    tty: &mut W,
    had_mouse: bool,
    top: u16,
    height: u16,
) -> io::Result<()> {
    cleanup(tty, top, height)?;
    if had_mouse {
        let _ = tty.execute(DisableMouseCapture);
    }
    terminal::disable_raw_mode()?;
    tty.queue(cursor::Show)?;
    tty.flush()?;

    // Hand control back to the shell. The kernel suspends us until a
    // SIGCONT (typically `fg`) wakes us up.
    unsafe {
        libc::raise(libc::SIGTSTP);
    }

    // Resumed. Re-arm everything in the same order `run` did.
    terminal::enable_raw_mode()?;
    if had_mouse {
        tty.execute(EnableMouseCapture)?;
    }
    tty.queue(terminal::ScrollUp(height))?;
    tty.flush()?;
    let _ = Print("");
    Ok(())
}
