//! Scrollbar widget for long lists.
//!
//! Renders a visible scrollbar with a track and thumb.

use crate::ui::theme::theme;
use ratatui::prelude::*;

/// Render a scrollbar on the right border of a bordered area.
///
/// Uses `█` for the thumb and `│` for the track, overlaid on the right border.
/// When `border_override` is `Some(color)`, the track uses that color instead of the
/// theme's default border color.
pub fn render_scrollbar(
    frame: &mut Frame,
    col_area: Rect,
    total_items: usize,
    visible_items: usize,
    scroll_offset: usize,
    border_override: Option<Color>,
) {
    let track = col_area.inner(Margin::new(0, 1));
    draw_track(
        frame,
        track,
        total_items,
        visible_items,
        scroll_offset,
        border_override,
    );
}

/// Render a scrollbar for a borderless area (e.g., popup content areas).
///
/// Same layout but uses full area height without border offsets.
pub fn render_scrollbar_borderless(
    frame: &mut Frame,
    area: Rect,
    total_items: usize,
    visible_items: usize,
    scroll_offset: usize,
) {
    draw_track(frame, area, total_items, visible_items, scroll_offset, None);
}

fn draw_track(
    frame: &mut Frame,
    area: Rect,
    total: usize,
    visible: usize,
    first: usize,
    border: Option<Color>,
) {
    if area.is_empty() || visible >= total {
        return;
    }
    let colors = theme().colors;
    let (size, start) = calc_thumb(total, visible, first, usize::from(area.height));
    let thumb = start..start + size;
    let x = area.right() - 1;
    for offset in 0..area.height {
        let (symbol, color) = if thumb.contains(&usize::from(offset)) {
            ("█", colors.fg_secondary)
        } else {
            ("│", border.unwrap_or(colors.border))
        };
        if let Some(cell) = frame.buffer_mut().cell_mut((x, area.y + offset)) {
            cell.set_symbol(symbol).set_fg(color);
        }
    }
}

pub use crate::app::scrollbar::{calc_thumb, scroll_offset_from_y};
