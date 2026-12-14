//! Search popup screen (Ctrl+F).
//!
//! Local-first search with a combined ranked result list.

use crate::app::presentation::{search_result_count, search_window_size};
use crate::app::state::{SearchFocus, SearchTab};
#[cfg(test)]
use crate::library::models::SearchResults;
use crate::services::NavigationService;
use crate::ui::RenderState as AppState;
use crate::ui::theme::theme;

use ratatui::prelude::*;
use ratatui::widgets::{Block, Borders, Clear, List, ListItem, Paragraph};

/// Render the search popup as an overlay.
pub fn render(frame: &mut Frame, state: &AppState, area: Rect) {
    state.hit_regions.borrow_mut().artist_links.clear();
    let t = theme();

    let count = search_result_count(state);
    let (width, height) = search_window_size(&state.search.query, count > 0);
    let popup_area = state.dialog_rect(area, width, height);
    let queried = !state.search.query.trim().is_empty();
    state.hit_regions.borrow_mut().track_pane = None;

    // Clear the area behind the popup
    frame.render_widget(Clear, popup_area);
    crate::ui::widgets::register_popup_close(state, popup_area);

    let block = Block::default()
        .title(" Search ")
        .title_style(Style::default().fg(t.colors.fg_accent))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(t.colors.fg_accent))
        .style(Style::default().bg(t.colors.bg_primary));
    let inner = block.inner(popup_area);
    frame.render_widget(block, popup_area);

    // Split inner area: search input and results
    let chunks = ratatui::layout::Layout::default()
        .direction(ratatui::layout::Direction::Vertical)
        .constraints([
            ratatui::layout::Constraint::Length(3),
            ratatui::layout::Constraint::Min(0),
        ])
        .split(inner);

    let results_area = chunks[1];

    let height = usize::from(results_area.height);
    let offset = state
        .scroll
        .search
        .unwrap_or_else(|| {
            NavigationService::calc_scroll_offset(state.list_state.search_item_index, height, count)
        })
        .min(count.saturating_sub(height));

    {
        let mut hr = state.hit_regions.borrow_mut();
        hr.search_popup = Some(crate::app::presentation::SearchPopupRegions {
            outer: popup_area,
            hits: (offset..count)
                .take(height)
                .filter_map(|row| crate::app::library_details::SearchHit::at(state, row))
                .collect(),
            input_area: chunks[0],
            results_area,
        });
    }

    // Search input
    render_search_input(frame, state, chunks[0]);

    // Results
    if count == 0 {
        let message = if crate::app::handlers::dispatch_search::search_pending(state) {
            "Searching…"
        } else if queried {
            "No Results"
        } else {
            "Search Your Library"
        };
        frame.render_widget(Paragraph::new(message).centered(), results_area);
    } else {
        render_results(frame, state, results_area, offset, count);
    }
}

fn render_search_input(frame: &mut Frame, state: &AppState, area: Rect) {
    let t = theme();

    let is_input_focused = state.search.focus == SearchFocus::Input;

    let input_block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(if is_input_focused {
            t.colors.border_focused
        } else {
            t.colors.border
        }))
        .style(Style::default().bg(t.colors.bg_primary));

    let input_inner = input_block.inner(area);
    frame.render_widget(input_block, area);

    let query_text = state.search.query.clone();
    let fg = if is_input_focused {
        t.colors.fg_primary
    } else {
        t.colors.fg_muted
    };
    let input = Paragraph::new(query_text).style(Style::default().fg(fg));
    frame.render_widget(input, input_inner);
    if is_input_focused {
        crate::ui::widgets::text_input::render(
            frame,
            state,
            input_inner,
            crate::app::terminal_text::Target::Search,
            Style::default().fg(fg).bg(t.colors.bg_primary),
        );
    }
}

fn render_results(frame: &mut Frame, state: &AppState, area: Rect, offset: usize, total: usize) {
    use crate::app::handlers::dispatch_search::resolve_global_index;
    let height = usize::from(area.height);
    let selected = state.list_state.search_item_index;
    let theme = theme();
    let mut links = Vec::new();
    let mut items = Vec::new();
    for (line, row) in (offset..total).take(height).enumerate() {
        let label = if state.search.query.is_empty() {
            let result = &state.search.recent[row];
            format!("{} · {}", result.kind_label(), result.label)
        } else if let Some((results, (kind, i))) = state
            .search
            .results
            .as_ref()
            .and_then(|results| Some((results, resolve_global_index(results, row)?)))
        {
            let (title, artist) = match kind {
                SearchTab::Artists => {
                    let a = &results.artists[i];
                    links.push((line, a.title.as_str(), Some(a.rating_key.as_str())));
                    (&a.title, None)
                }
                SearchTab::Albums => {
                    let a = &results.albums[i];
                    links.push((line, a.artist_name(), a.parent_rating_key.as_deref()));
                    (&a.title, Some(a.artist_name()))
                }
                SearchTab::Tracks => {
                    let t = &results.tracks[i];
                    links.push((line, t.track_artist(), t.grandparent_rating_key.as_deref()));
                    (&t.title, Some(t.track_artist()))
                }
                SearchTab::Playlists => (&results.playlists[i].title, None),
                SearchTab::Genres => (&results.genres[i].title, None),
                SearchTab::Global => unreachable!(),
            };
            match artist {
                Some(name) => format!("{} · {title} — {name}", kind.result_kind()),
                None => format!("{} · {title}", kind.result_kind()),
            }
        } else {
            String::new()
        };
        let style = if row != selected {
            Style::default().fg(theme.colors.fg_primary)
        } else if state.search.focus == SearchFocus::Results {
            Style::default()
                .fg(theme.colors.selection_text)
                .bg(theme.colors.selection_bar_bg)
        } else {
            theme.colors.inactive_row()
        };
        items.push(ListItem::new(label).style(theme.library_row(row).patch(style)));
    }
    frame.render_widget(List::new(items), area);
    if total > height {
        crate::ui::widgets::render_scrollbar_borderless(frame, area, total, height, offset);
    }
    for (line, name, key) in links {
        crate::ui::artist_links::visible(
            frame,
            state,
            Rect::new(area.x, area.y + line as u16, area.width, 1),
            name,
            key,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{Terminal, backend::TestBackend};

    #[test]
    fn scrolled_library_results_keep_full_width_bands_and_selection() {
        let mut terminal = Terminal::new(TestBackend::new(24, 3)).unwrap();
        let t = theme();
        terminal
            .draw(|frame| {
                let mut state = crate::app::AppState::new();
                state.search.query = "track".into();
                state.search.focus = SearchFocus::Results;
                state.search.results = Some(SearchResults {
                    tracks: ["zero", "one", "two", "three"]
                        .map(|title| crate::library::models::Track {
                            title: title.into(),
                            ..Default::default()
                        })
                        .into(),
                    ..Default::default()
                });
                state.list_state.search_item_index = 3;
                state.scroll.search = Some(1);
                let input = AppState {
                    app: &state,
                    hit_regions: Default::default(),
                    overlays: true,
                    host: crate::ui::OutputHost::Terminal,
                    marquee: Default::default(),
                    marquee_subtitle: Default::default(),
                };
                render_results(frame, &input, Rect::new(0, 0, 24, 3), 1, 4);
            })
            .unwrap();
        let buffer = terminal.backend().buffer();
        let band = t.library_row(1).bg.unwrap();
        assert_eq!(buffer[(1, 0)].bg, band);
        assert_eq!(buffer[(20, 0)].bg, band);
        assert_ne!(buffer[(20, 1)].bg, band);
        assert_eq!(buffer[(20, 2)].bg, t.colors.selection_bar_bg);
    }
}
