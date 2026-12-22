//! Drawing on ratatui's test backend.

use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::{Frame, Terminal};

use crate::theme::Theme;

/// A theme without colours: what the snapshots show has to carry every meaning.
pub(crate) fn plain() -> Theme {
    Theme::new(false, false)
}

/// What one drawing leaves on a screen of this size.
pub(crate) fn cells(width: u16, height: u16, f: impl FnOnce(&mut Frame)) -> Buffer {
    let mut t = Terminal::new(TestBackend::new(width, height)).unwrap_or_else(|e| match e {});
    t.draw(f).unwrap_or_else(|e| match e {});
    t.backend().buffer().clone()
}

/// The same as lines of text.
pub(crate) fn draw(width: u16, height: u16, f: impl FnOnce(&mut Frame)) -> String {
    let mut t = Terminal::new(TestBackend::new(width, height)).unwrap_or_else(|e| match e {});
    t.draw(f).unwrap_or_else(|e| match e {});
    t.backend().to_string()
}
