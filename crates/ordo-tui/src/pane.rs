//! A pane: a title in a horizontal line, and what it holds below (spec 17.2).

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};

use ordo_exec::visible::field;

use crate::fit;
use crate::theme::Theme;

/// A horizontal line over the whole of `area`'s first row.
pub(crate) fn rule(f: &mut Frame, area: Rect, theme: Theme) {
    let line = theme.rule().repeat(usize::from(area.width));
    f.render_widget(Line::styled(line, theme.dim()), row(area, 0));
}

/// Row `n` of `area`; empty below its end.
pub(crate) fn row(area: Rect, n: u16) -> Rect {
    let height = u16::from(n < area.height);
    Rect::new(area.x, area.y.saturating_add(n), area.width, height)
}

/// What is left of `area` below its first `n` rows.
pub(crate) fn below(area: Rect, n: u16) -> Rect {
    let n = n.min(area.height);
    Rect::new(area.x, area.y + n, area.width, area.height - n)
}

/// Draws the title of a pane; what is left for its contents. The title of the pane that has
/// the focus is drawn as the selected row is, so it shows without colours too.
pub fn pane(f: &mut Frame, area: Rect, title: &str, focused: bool, theme: Theme) -> Rect {
    rule(f, area, theme);
    let room = usize::from(area.width).saturating_sub(6);
    let title = format!(" {} ", fit::cut(&field(title), room, theme.cut()));
    let style = if focused {
        theme.chosen()
    } else {
        theme.strong()
    };
    let start = area.width.min(1);
    let at = Rect::new(
        area.x + start,
        area.y,
        area.width - start,
        area.height.min(1),
    );
    f.render_widget(Span::styled(title, style), at);
    below(area, 1)
}

/// Two areas, a list above what it is about: the list takes what `rows` need with the title, at
/// most two fifths of the height.
pub fn stacked(area: Rect, rows: usize) -> (Rect, Rect) {
    let most = area.height * 2 / 5;
    let height = u16::try_from(rows + 1)
        .unwrap_or(u16::MAX)
        .clamp(5, most.max(5));
    let height = height.min(area.height);
    (Rect { height, ..area }, below(area, height))
}

/// Two areas next to each other with a vertical line between them; the left one takes
/// `percent` of the width.
pub fn beside(f: &mut Frame, area: Rect, percent: u16, theme: Theme) -> (Rect, Rect) {
    let left = u32::from(area.width) * u32::from(percent.min(100)) / 100;
    let left = u16::try_from(left).unwrap_or(area.width);
    let bar = Rect::new(
        area.x + left,
        area.y,
        (area.width - left).min(1),
        area.height,
    );
    for n in 0..bar.height {
        f.render_widget(Span::styled(theme.bar(), theme.dim()), row(bar, n));
    }
    let right = left + bar.width;
    (
        Rect::new(area.x, area.y, left, area.height),
        Rect::new(area.x + right, area.y, area.width - right, area.height),
    )
}
