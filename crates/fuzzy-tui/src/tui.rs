//! Minimal interactive fuzzy finder loop.
//!
//! Layout (rendered top-down, takes `height` rows at the bottom of the
//! current terminal):
//!
//! ```text
//!     ...                       (older results, scrolled)
//!   > selected line             (current cursor — reverse video)
//!     another match
//!     another match
//!   3/127                       (status: matched / total)
//!   > query_                    (prompt + query buffer + cursor)
//! ```
//!
//! The view never enters the alternate screen — fzf-style we draw at
//! the bottom of the existing scrollback, scroll the terminal up to
//! make room, and clear those rows on exit. This keeps the user's
//! prior shell output visible.

use std::io::{self, BufRead, Read, Write};
use std::time::Duration;

use crossterm::{
    cursor,
    event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers},
    style::{Attribute, Color, Print, ResetColor, SetAttribute, SetForegroundColor},
    terminal::{self, Clear, ClearType, ScrollUp},
    QueueableCommand,
};

use fuzzy_matcher::{
    default_tiebreaks_for_scheme, sort_key, Matcher, MatcherOptions, PatternMatch, Scheme,
    Tiebreak,
};

const HEIGHT: u16 = 20;

pub struct InteractiveOptions {
    pub matcher_opts: MatcherOptions,
    pub initial_query: String,
    pub scheme: Scheme,
    pub multi: bool,
    pub prompt: String,
    pub header_lines: Vec<String>,
    pub reverse: bool,
}

impl Default for InteractiveOptions {
    fn default() -> Self {
        Self {
            matcher_opts: MatcherOptions::default(),
            initial_query: String::new(),
            scheme: Scheme::Default,
            multi: false,
            prompt: "> ".to_string(),
            header_lines: Vec::new(),
            reverse: false,
        }
    }
}

#[derive(Debug)]
pub enum Outcome {
    /// User accepted a selection — print it on stdout and exit 0.
    /// `lines` carries every accepted line (length 1 for single-select,
    /// 0..N for multi-select), and `query` is the final query buffer.
    Selected { lines: Vec<String>, query: String },
    /// User cancelled (Esc / Ctrl-C / Ctrl-D / Ctrl-Q).
    Cancelled { query: String },
}

/// Drive an interactive fuzzy session against the given inputs.
pub fn run(inputs: Vec<String>, opts: InteractiveOptions) -> io::Result<Outcome> {
    let mut tty = open_tty_writer()?;
    let _raw = RawGuard::enter()?;
    // Reserve `HEIGHT` rows by scrolling the buffer up and parking the
    // cursor at the top of the cleared area.
    tty.queue(ScrollUp(HEIGHT))?;
    let (_, rows) = terminal::size()?;
    let top = rows.saturating_sub(HEIGHT);

    let tiebreaks = default_tiebreaks_for_scheme(opts.scheme);
    let mut state = State::new(inputs, opts.matcher_opts, tiebreaks);
    state.multi = opts.multi;
    state.prompt = opts.prompt;
    state.header_lines = opts.header_lines;
    state.reverse = opts.reverse;
    if !opts.initial_query.is_empty() {
        state.set_query(opts.initial_query);
    }

    let outcome = loop {
        render(&mut tty, &state, top)?;
        tty.flush()?;
        if !event::poll(Duration::from_millis(500))? {
            continue;
        }
        match event::read()? {
            Event::Key(key) => {
                if key.kind != KeyEventKind::Press {
                    continue;
                }
                match handle_key(&mut state, key) {
                    Action::Continue => {}
                    Action::Accept => {
                        let lines = state.accepted_lines();
                        break Outcome::Selected {
                            lines,
                            query: state.query.clone(),
                        };
                    }
                    Action::Cancel => {
                        break Outcome::Cancelled {
                            query: state.query.clone(),
                        };
                    }
                }
            }
            Event::Resize(_, _) => {
                // Just re-render; future revs can recompute `top`.
            }
            _ => {}
        }
    };
    cleanup(&mut tty, top)?;
    Ok(outcome)
}

struct State {
    inputs: Vec<String>,
    matcher: Matcher,
    tiebreaks: Vec<Tiebreak>,
    query: String,
    /// Cached match results, sorted, freshest scan.
    hits: Vec<Hit>,
    /// Cursor (highlighted item) within `hits`.
    cursor: usize,
    /// Multi-select mode toggle.
    multi: bool,
    /// Indices into `inputs` that the user has marked (Tab). Insertion
    /// order is preserved on accept.
    marks: Vec<usize>,
    /// Prompt string rendered before the query buffer.
    prompt: String,
    /// Static header lines rendered above the list (or below in reverse).
    header_lines: Vec<String>,
    /// Reverse layout: prompt + header at the top, list below.
    reverse: bool,
}

#[derive(Clone)]
struct Hit {
    line_idx: usize,
    positions: Option<Vec<usize>>,
}

enum Action {
    Continue,
    Accept,
    Cancel,
}

impl State {
    fn new(inputs: Vec<String>, opts: MatcherOptions, tiebreaks: Vec<Tiebreak>) -> Self {
        // We always want positions for highlighting in the TUI.
        let mut opts = opts;
        opts.pattern.with_pos = true;
        let matcher = Matcher::new("", opts);
        let mut s = Self {
            inputs,
            matcher,
            tiebreaks,
            query: String::new(),
            hits: Vec::new(),
            cursor: 0,
            multi: false,
            marks: Vec::new(),
            prompt: "> ".to_string(),
            header_lines: Vec::new(),
            reverse: false,
        };
        s.refresh_hits();
        s
    }

    fn set_query(&mut self, q: String) {
        if q == self.query {
            return;
        }
        self.query = q;
        self.matcher.set_query(&self.query);
        self.refresh_hits();
    }

    fn refresh_hits(&mut self) {
        let mut hits = Vec::new();
        for (idx, line) in self.inputs.iter().enumerate() {
            let Some(m) = self.matcher.match_str(line) else { continue };
            hits.push((sort_key_for(&m, line, &self.tiebreaks, idx), m, idx));
        }
        hits.sort_by(|a, b| a.0.cmp(&b.0));
        self.hits = hits
            .into_iter()
            .map(|(_, m, idx)| Hit {
                line_idx: idx,
                positions: m.positions,
            })
            .collect();
        self.cursor = self.cursor.min(self.hits.len().saturating_sub(1));
    }

    fn selected_line(&self) -> &str {
        if self.hits.is_empty() {
            return "";
        }
        &self.inputs[self.hits[self.cursor].line_idx]
    }

    fn move_cursor(&mut self, delta: i32) {
        if self.hits.is_empty() {
            return;
        }
        let len = self.hits.len() as i32;
        let mut c = self.cursor as i32 + delta;
        c = c.clamp(0, len - 1);
        self.cursor = c as usize;
    }

    /// Toggle the mark for the line currently under the cursor.
    /// No-op when not in multi mode or when the list is empty.
    fn toggle_mark(&mut self) {
        if !self.multi || self.hits.is_empty() {
            return;
        }
        let idx = self.hits[self.cursor].line_idx;
        if let Some(pos) = self.marks.iter().position(|&m| m == idx) {
            self.marks.remove(pos);
        } else {
            self.marks.push(idx);
        }
    }

    /// Lines to emit on accept: every marked line in mark-order, or
    /// (if nothing marked) the current cursor line.
    fn accepted_lines(&self) -> Vec<String> {
        if self.marks.is_empty() {
            if self.hits.is_empty() {
                Vec::new()
            } else {
                vec![self.selected_line().to_string()]
            }
        } else {
            self.marks
                .iter()
                .map(|&i| self.inputs[i].clone())
                .collect()
        }
    }

    fn is_marked(&self, line_idx: usize) -> bool {
        self.marks.iter().any(|&m| m == line_idx)
    }
}

fn sort_key_for(m: &PatternMatch, line: &str, tbs: &[Tiebreak], idx: usize) -> Vec<u16> {
    let mut k = sort_key(m.score, m, line, tbs);
    k.push(((idx as u32) >> 16) as u16);
    k.push(((idx as u32) & 0xFFFF) as u16);
    k
}

// ---------------------------------------------------------------------------
// I/O helpers
// ---------------------------------------------------------------------------

fn handle_key(state: &mut State, key: KeyEvent) -> Action {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let shift = key.modifiers.contains(KeyModifiers::SHIFT);
    match (key.code, ctrl) {
        (KeyCode::Esc, _) => Action::Cancel,
        (KeyCode::Char('c'), true) | (KeyCode::Char('d'), true) | (KeyCode::Char('q'), true) => {
            Action::Cancel
        }
        (KeyCode::Enter, _) => Action::Accept,
        (KeyCode::Tab, _) => {
            // Tab toggles the current line; in fzf, BTab (Shift-Tab)
            // toggles + moves up. Without `--multi`, it's a no-op.
            state.toggle_mark();
            if shift {
                state.move_cursor(-1);
            } else {
                state.move_cursor(1);
            }
            Action::Continue
        }
        (KeyCode::BackTab, _) => {
            state.toggle_mark();
            state.move_cursor(-1);
            Action::Continue
        }
        (KeyCode::Up, _) | (KeyCode::Char('p'), true) | (KeyCode::Char('k'), true) => {
            // Cursor near the top of the list goes "up" (smaller index).
            state.move_cursor(-1);
            Action::Continue
        }
        (KeyCode::Down, _) | (KeyCode::Char('n'), true) | (KeyCode::Char('j'), true) => {
            state.move_cursor(1);
            Action::Continue
        }
        (KeyCode::Backspace, _) => {
            let mut q = state.query.clone();
            q.pop();
            state.set_query(q);
            Action::Continue
        }
        (KeyCode::Char('w'), true) => {
            // Delete previous word.
            let mut q = state.query.clone();
            while q.chars().last().map_or(false, |c| c.is_whitespace()) {
                q.pop();
            }
            while q.chars().last().map_or(false, |c| !c.is_whitespace()) {
                q.pop();
            }
            state.set_query(q);
            Action::Continue
        }
        (KeyCode::Char('u'), true) => {
            state.set_query(String::new());
            Action::Continue
        }
        (KeyCode::Char(ch), false) => {
            // Plain printable character — append to query.
            let mut q = state.query.clone();
            q.push(ch);
            state.set_query(q);
            Action::Continue
        }
        _ => Action::Continue,
    }
}

fn render<W: Write>(out: &mut W, state: &State, top: u16) -> io::Result<()> {
    let total = state.inputs.len();
    let matched = state.hits.len();

    // Reserve rows: 1 for prompt, 1 for status, header_lines.len() for header.
    let header_rows = state.header_lines.len();
    let list_rows = (HEIGHT as usize)
        .saturating_sub(2)
        .saturating_sub(header_rows);

    // Slot row indices within the pane (0..HEIGHT).
    let (list_start, status_row, prompt_row, header_start) = if state.reverse {
        // prompt | status | header | list
        (
            (2 + header_rows) as u16,
            1u16,
            0u16,
            2u16,
        )
    } else {
        // list | header | status | prompt
        (
            0u16,
            (list_rows + header_rows) as u16,
            (list_rows + header_rows + 1) as u16,
            list_rows as u16,
        )
    };

    let first = if state.cursor >= list_rows {
        state.cursor + 1 - list_rows
    } else {
        0
    };

    // List rows.
    for row in 0..list_rows {
        out.queue(cursor::MoveTo(0, top + list_start + row as u16))?;
        out.queue(Clear(ClearType::CurrentLine))?;
        let item_idx = first + row;
        if let Some(hit) = state.hits.get(item_idx) {
            let cursor_here = item_idx == state.cursor;
            let cursor_glyph = if cursor_here { '>' } else { ' ' };
            let mark_glyph = if state.is_marked(hit.line_idx) {
                '*'
            } else {
                ' '
            };
            if cursor_here {
                out.queue(SetAttribute(Attribute::Reverse))?;
            }
            out.queue(Print(format!("{cursor_glyph} {mark_glyph} ")))?;
            let line = &state.inputs[hit.line_idx];
            write_with_positions(out, line, hit.positions.as_deref())?;
            if cursor_here {
                out.queue(SetAttribute(Attribute::Reset))?;
            }
        }
    }

    // Header lines.
    for (i, hline) in state.header_lines.iter().enumerate() {
        out.queue(cursor::MoveTo(0, top + header_start + i as u16))?;
        out.queue(Clear(ClearType::CurrentLine))?;
        out.queue(SetForegroundColor(Color::Cyan))?;
        out.queue(Print(hline))?;
        out.queue(ResetColor)?;
    }

    // Status line.
    out.queue(cursor::MoveTo(0, top + status_row))?;
    out.queue(Clear(ClearType::CurrentLine))?;
    out.queue(SetForegroundColor(Color::Yellow))?;
    let mark_suffix = if state.multi && !state.marks.is_empty() {
        format!(" ({} marked)", state.marks.len())
    } else {
        String::new()
    };
    out.queue(Print(format!("  {}/{}{}", matched, total, mark_suffix)))?;
    out.queue(ResetColor)?;

    // Prompt.
    out.queue(cursor::MoveTo(0, top + prompt_row))?;
    out.queue(Clear(ClearType::CurrentLine))?;
    out.queue(SetForegroundColor(Color::Cyan))?;
    out.queue(Print(&state.prompt))?;
    out.queue(ResetColor)?;
    out.queue(Print(&state.query))?;
    out.queue(cursor::Show)?;
    Ok(())
}

/// Emit `line`, highlighting the rune indices in `positions` with bold red.
fn write_with_positions<W: Write>(
    out: &mut W,
    line: &str,
    positions: Option<&[usize]>,
) -> io::Result<()> {
    let Some(positions) = positions else {
        out.queue(Print(line))?;
        return Ok(());
    };
    let mut sorted: Vec<usize> = positions.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    let mut next = 0usize;
    let mut highlighting = false;
    for (idx, ch) in line.chars().enumerate() {
        let want = sorted.get(next).copied() == Some(idx);
        if want && !highlighting {
            out.queue(SetForegroundColor(Color::Red))?;
            out.queue(SetAttribute(Attribute::Bold))?;
            highlighting = true;
        } else if !want && highlighting {
            out.queue(SetAttribute(Attribute::NormalIntensity))?;
            out.queue(ResetColor)?;
            highlighting = false;
        }
        let mut buf = [0u8; 4];
        out.queue(Print(ch.encode_utf8(&mut buf).to_string()))?;
        if want {
            next += 1;
        }
    }
    if highlighting {
        out.queue(SetAttribute(Attribute::NormalIntensity))?;
        out.queue(ResetColor)?;
    }
    Ok(())
}

fn cleanup<W: Write>(out: &mut W, top: u16) -> io::Result<()> {
    for row in 0..HEIGHT {
        out.queue(cursor::MoveTo(0, top + row))?;
        out.queue(Clear(ClearType::CurrentLine))?;
    }
    out.queue(cursor::MoveTo(0, top))?;
    out.queue(cursor::Show)?;
    out.flush()
}

/// Read all of stdin into a list. Used when the user pipes input in.
/// `read0 = true` switches to NUL-delimited records.
pub fn read_stdin_records(read0: bool) -> io::Result<Vec<String>> {
    let stdin = io::stdin();
    let mut reader = stdin.lock();
    if !read0 {
        let mut lines = Vec::new();
        for line in reader.by_ref().lines() {
            lines.push(line?);
        }
        return Ok(lines);
    }
    let mut out = Vec::new();
    let mut buf = Vec::new();
    loop {
        buf.clear();
        let n = reader.read_until(b'\0', &mut buf)?;
        if n == 0 {
            break;
        }
        if buf.last() == Some(&b'\0') {
            buf.pop();
        }
        out.push(
            String::from_utf8(std::mem::take(&mut buf))
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?,
        );
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// TTY plumbing
// ---------------------------------------------------------------------------

/// Open a writable handle to the controlling TTY. We avoid stdout
/// because the user pipes input in on stdin, and we want the result of
/// the selection on stdout.
fn open_tty_writer() -> io::Result<std::fs::File> {
    std::fs::OpenOptions::new()
        .write(true)
        .read(true)
        .open("/dev/tty")
}

/// RAII wrapper that puts the terminal into raw mode and restores it
/// on drop, even if a panic propagates through the loop.
struct RawGuard;

impl RawGuard {
    fn enter() -> io::Result<Self> {
        terminal::enable_raw_mode()?;
        Ok(Self)
    }
}

impl Drop for RawGuard {
    fn drop(&mut self) {
        let _ = terminal::disable_raw_mode();
    }
}
