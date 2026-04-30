//! Pure geometry types and helpers used by the TUI render pass.
//!
//! Lives outside `tui.rs` because none of these depend on `State`
//! and they're verbose enough to dominate file scrolling.
//!
//! Owners of layout-but-State-coupled code (`compute_geom`,
//! `draw_border`) live next to `render` in `tui.rs` since they read
//! many State fields.

use std::io::{self, Write};

use crossterm::{cursor, style::Print, QueueableCommand};

// ---------------------------------------------------------------------------
// Insets / BorderStyle
// ---------------------------------------------------------------------------

/// Whitespace inset on each side of an area. All values in
/// rows/columns; right/left are columns, top/bottom are rows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Insets {
    pub top: u16,
    pub right: u16,
    pub bottom: u16,
    pub left: u16,
}

/// Border style. `None` means no border drawn at all (zero rows/cols
/// consumed). Other styles consume one row top + bottom and one col
/// left + right.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BorderStyle {
    None,
    Sharp,
    Rounded,
    Bold,
    Double,
}

impl BorderStyle {
    /// `(top_left, top, top_right, vert, bot_left, bot, bot_right)`
    /// box-drawing characters.
    pub(super) fn glyphs(self) -> Option<[char; 7]> {
        match self {
            BorderStyle::None => None,
            BorderStyle::Sharp => Some(['┌', '─', '┐', '│', '└', '─', '┘']),
            BorderStyle::Rounded => Some(['╭', '─', '╮', '│', '╰', '─', '╯']),
            BorderStyle::Bold => Some(['┏', '━', '┓', '┃', '┗', '━', '┛']),
            BorderStyle::Double => Some(['╔', '═', '╗', '║', '╚', '═', '╝']),
        }
    }

    pub(super) fn rows(self) -> u16 {
        if self.glyphs().is_some() { 1 } else { 0 }
    }
}

// ---------------------------------------------------------------------------
// Preview window placement / size
// ---------------------------------------------------------------------------

/// Where the preview pane sits relative to the result list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewPlacement {
    Right,
    Left,
    Up,
    Down,
}

/// How big the preview pane is, expressed as a fraction of the
/// available area or a fixed cell count.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewSize {
    /// Percentage of the inner area (1..=99).
    Percent(u16),
    /// Fixed number of rows (for Up/Down) or columns (for Left/Right).
    Cells(u16),
}

/// Parsed `--preview-window` spec.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PreviewWindow {
    pub placement: PreviewPlacement,
    pub size: PreviewSize,
}

impl Default for PreviewWindow {
    fn default() -> Self {
        Self {
            placement: PreviewPlacement::Right,
            size: PreviewSize::Percent(50),
        }
    }
}

impl PreviewWindow {
    /// Parse `[POSITION][:SIZE]`, e.g. `right:50%`, `down:10`,
    /// `left`, `:30%`. Default position is `right`, default size 50%.
    pub fn parse(spec: &str) -> Result<Self, String> {
        let mut placement = PreviewPlacement::Right;
        let mut size = PreviewSize::Percent(50);
        let (pos, sz) = match spec.split_once(':') {
            Some((p, s)) => (p, Some(s)),
            None => (spec, None),
        };
        let pos = pos.trim();
        if !pos.is_empty() {
            placement = match pos.to_ascii_lowercase().as_str() {
                "right" => PreviewPlacement::Right,
                "left" => PreviewPlacement::Left,
                "up" | "top" => PreviewPlacement::Up,
                "down" | "bottom" => PreviewPlacement::Down,
                other => return Err(format!("unknown position {other:?}")),
            };
        }
        if let Some(s) = sz {
            let s = s.trim();
            if let Some(pct) = s.strip_suffix('%') {
                let n: u16 = pct.parse().map_err(|e| format!("invalid percent {s:?}: {e}"))?;
                if !(1..=99).contains(&n) {
                    return Err(format!("preview size {n}% must be between 1 and 99"));
                }
                size = PreviewSize::Percent(n);
            } else {
                let n: u16 = s.parse().map_err(|e| format!("invalid size {s:?}: {e}"))?;
                if n == 0 {
                    return Err("preview size must be > 0".into());
                }
                size = PreviewSize::Cells(n);
            }
        }
        Ok(Self { placement, size })
    }
}

// ---------------------------------------------------------------------------
// Resolved layout rectangles
// ---------------------------------------------------------------------------

/// Resolved layout rectangles for one render pass. Built by
/// `compute_geom` (in `tui.rs`); consumed by render and the preview
/// renderer.
pub(super) struct Geom {
    /// Outer pane (after applying margin) — where the border is drawn.
    pub pane_top: u16,
    pub pane_left: u16,
    pub pane_width: u16,
    pub pane_height: u16,
    /// List sub-rect within the inner area. When no preview is
    /// configured this equals the inner area.
    pub list_top: u16,
    pub list_left: u16,
    pub list_width: u16,
    pub list_height: u16,
    /// Preview sub-rect; zero-sized when no preview is configured.
    pub preview_top: u16,
    pub preview_left: u16,
    pub preview_width: u16,
    pub preview_height: u16,
}

/// Split a rectangle for the preview pane. Returns
/// `(list_top, list_left, list_w, list_h, preview_top, preview_left,
/// preview_w, preview_h)`. Reserves one separator row/column.
pub(super) fn split_for_preview(
    top: u16,
    left: u16,
    w: u16,
    h: u16,
    win: PreviewWindow,
) -> (u16, u16, u16, u16, u16, u16, u16, u16) {
    let along_horizontal = matches!(
        win.placement,
        PreviewPlacement::Right | PreviewPlacement::Left
    );
    let total = if along_horizontal { w } else { h };
    let preview = match win.size {
        PreviewSize::Percent(p) => (total as u32 * p as u32 / 100) as u16,
        PreviewSize::Cells(n) => n.min(total.saturating_sub(1)),
    }
    .max(1)
    .min(total.saturating_sub(1));
    let list_main = total.saturating_sub(preview).saturating_sub(1); // 1 for separator

    match win.placement {
        PreviewPlacement::Right => (
            top, left, list_main, h, top, left + list_main + 1, preview, h,
        ),
        PreviewPlacement::Left => (
            top, left + preview + 1, list_main, h, top, left, preview, h,
        ),
        PreviewPlacement::Down => (
            top, left, w, list_main, top + list_main + 1, left, w, preview,
        ),
        PreviewPlacement::Up => (
            top + preview + 1, left, w, list_main, top, left, w, preview,
        ),
    }
}

/// Clear `width` columns at `(col, row)` and leave the cursor parked
/// at `(col, row)`. We can't use `Clear(CurrentLine)` once we have
/// margins or borders since it would erase content outside the pane.
pub(super) fn clear_row<W: Write>(
    out: &mut W,
    col: u16,
    row: u16,
    width: u16,
) -> io::Result<()> {
    out.queue(cursor::MoveTo(col, row))?;
    out.queue(Print(" ".repeat(width as usize)))?;
    out.queue(cursor::MoveTo(col, row))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_window_parses_variants() {
        let w = PreviewWindow::parse("right:50%").unwrap();
        assert_eq!(w.placement, PreviewPlacement::Right);
        assert_eq!(w.size, PreviewSize::Percent(50));
        let w = PreviewWindow::parse("down:10").unwrap();
        assert_eq!(w.placement, PreviewPlacement::Down);
        assert_eq!(w.size, PreviewSize::Cells(10));
        let w = PreviewWindow::parse("left").unwrap();
        assert_eq!(w.placement, PreviewPlacement::Left);
        assert_eq!(w.size, PreviewSize::Percent(50));
        assert!(PreviewWindow::parse("right:0%").is_err());
        assert!(PreviewWindow::parse("right:200%").is_err());
        assert!(PreviewWindow::parse("nope:50%").is_err());
    }
}
