//! Sort popup renderer (Ctrl+S).

use crate::ui::RenderState as AppState;
use crate::ui::theme::theme;

use ratatui::prelude::*;
use ratatui::widgets::{Block, Borders, Clear, Paragraph};

/// Render the sort popup as an overlay.
pub fn render(frame: &mut Frame, state: &AppState, area: Rect) {
    let popup = match state.popups.sort() {
        Some(p) => p,
        None => return,
    };
    let t = theme();

    use crate::app::view_options as options;
    let popup_area = state.dialog_rect(area, options::WINDOW_WIDTH, options::WINDOW_HEIGHT);

    frame.render_widget(Clear, popup_area);
    crate::ui::widgets::register_popup_close(state, popup_area);

    let title = format!(
        " {} ",
        crate::util::truncate_middle(
            &format!("View Options · {}", popup.column_title),
            popup_area.width.saturating_sub(4) as usize
        )
    );
    let block = Block::default()
        .title(title)
        .title_style(Style::default().fg(t.colors.fg_accent))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(t.colors.fg_accent))
        .style(Style::default().bg(t.colors.bg_primary));
    let inner = block.inner(popup_area);
    frame.render_widget(block, popup_area);

    let choices = options::choices(state, popup);
    // Use the same ordered groups as the GUI. Long labels get a full row.
    let mut rows = Vec::new();
    let mut headings = Vec::new();
    let mut y = 0usize;
    let mut index = 0;
    for group in choices.chunk_by(|a, b| options::group(a.id) == options::group(b.id)) {
        headings.push((y, options::group(group[0].id).label()));
        y += 1;
        let mut second = false;
        for option in group {
            let half = inner.width / 2;
            let paired = half >= 20 && option.label.len() + 4 <= usize::from(half);
            if second && !paired {
                y += 1;
                second = false;
            }
            let mark = match (option.kind, option.checked) {
                (options::Kind::Radio, true) => "●",
                (options::Kind::Radio, false) => "○",
                (options::Kind::Checkbox, true) => "☑",
                (options::Kind::Checkbox, false) => "☐",
            };
            rows.push((
                index,
                y,
                if second { half } else { 0 },
                if paired { half } else { inner.width },
                format!(" {mark} {}", option.label),
            ));
            index += 1;
            if !paired || second {
                y += 1;
            }
            second = paired && !second;
        }
        y += usize::from(second);
    }
    let slider_index = choices.len();
    let slider_available = options::artwork_size_available(state, popup.column_idx);
    if slider_available {
        let size = options::artwork_size(state, popup.column_idx);
        let track: String = (0..=options::MAX_GRID_ARTWORK_SIZE)
            .map(|step| if step == size { '●' } else { '─' })
            .collect();
        rows.push((index, y, 0, inner.width, format!(" Artwork Size  {track}")));
        index += 1;
        y += 1;
    }
    if options::artist_refresh(state, popup.column_idx).is_some() {
        rows.push((
            index,
            y,
            0,
            inner.width,
            format!(" {}", options::REFRESH_ARTIST_LABEL),
        ));
    }
    let first = rows.get(popup.selected_index).map_or(0, |row| {
        (row.1 + 1).saturating_sub(usize::from(inner.height))
    });
    let visible_y = |row: usize| {
        row.checked_sub(first)
            .filter(|y| *y < usize::from(inner.height))
            .map(|y| inner.y + y as u16)
    };
    for (row, heading) in headings {
        if let Some(y) = visible_y(row) {
            frame.render_widget(
                Paragraph::new(heading).style(Style::default().fg(t.colors.fg_muted)),
                Rect::new(inner.x, y, inner.width, 1),
            );
        }
    }
    let mut controls = Vec::new();
    let mut artwork_slider = None;
    for (i, row, x, width, label) in rows {
        let Some(y) = visible_y(row) else { continue };
        let rect = Rect::new(inner.x + x, y, width, 1);
        let style = if i == popup.selected_index {
            Style::default()
                .bg(t.colors.bg_selection)
                .fg(t.colors.selection_text)
        } else {
            Style::default().fg(t.colors.fg_primary)
        };
        frame.render_widget(Paragraph::new(label).style(style), rect);
        controls.push((rect, i));
        if slider_available && i == slider_index && width >= 24 {
            artwork_slider = Some(Rect::new(rect.x + 15, y, 9, 1));
        }
    }
    state.hit_regions.borrow_mut().sort_popup = Some(crate::app::presentation::SortPopupRegions {
        outer: popup_area,
        controls,
        artwork_slider,
    });
}
