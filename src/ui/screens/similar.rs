//! Similar content popup overlay.
//!
//! Shows albums or tracks sonically similar to the selected item,
//! rendered as a centered popup over the previous view.

use crate::app::state::SimilarMode;
use crate::services::NavigationService;
use crate::ui::RenderState as AppState;
use crate::ui::layout::centered_rect;
use crate::ui::theme::theme;
use crate::util::{format_duration, truncate_middle};

use ratatui::prelude::*;
use ratatui::widgets::{Block, Borders, Clear, List, ListItem, Paragraph, Wrap};

/// Render the similar content popup overlay.
pub fn render(frame: &mut Frame, state: &AppState, area: Rect) {
    state.hit_regions.borrow_mut().artist_links.clear();
    let t = theme();

    // Centered popup: 65% wide, 80% tall
    let popup_area = centered_rect(65, 80, area);
    frame.render_widget(Clear, popup_area);
    crate::ui::widgets::register_popup_close(state, popup_area);
    let mode_label = match state.similar.mode {
        SimilarMode::Albums => "albums",
        SimilarMode::Tracks => "tracks",
        SimilarMode::Artists => "artists",
    };
    let title = format!(
        " similar {} to: {} ",
        mode_label, state.similar.source_title
    );
    let block = Block::default()
        .title(title)
        .title_style(Style::default().fg(t.colors.fg_accent))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(t.colors.fg_accent))
        .style(Style::default().bg(t.colors.bg_primary));
    let inner = block.inner(popup_area);
    frame.render_widget(block, popup_area);

    let results_inner = inner;
    let list_outer = popup_area;
    // Register hit regions for mouse handler (tab_hint set below after footer rendering)
    {
        let mut hr = state.hit_regions.borrow_mut();
        hr.similar_content = Some(crate::app::presentation::SimilarRegions {
            outer: popup_area,
            list_outer,
            inner: results_inner,
            rows_per_item: 2,
            tab_hint: None,
            retry_hint: None,
        });
    }

    if state.similar.request.is_loading() {
        let msg = match state.similar.mode {
            SimilarMode::Albums => "Loading similar albums...",
            SimilarMode::Tracks => "Loading similar tracks...",
            SimilarMode::Artists => "Loading similar artists...",
        };
        let loading = Paragraph::new(msg)
            .style(Style::default().fg(t.colors.fg_muted))
            .alignment(Alignment::Center);
        frame.render_widget(loading, inner);
        return;
    }

    // Split inner: content list + footer
    let content_height = inner.height.saturating_sub(1);
    let content_area = Rect::new(
        results_inner.x,
        results_inner.y,
        results_inner.width,
        content_height,
    );
    let footer_area = Rect::new(
        results_inner.x,
        inner.y + content_height,
        results_inner.width,
        1,
    );

    if let Some(error) = state.similar.request.error() {
        frame.render_widget(
            Paragraph::new(format!("Couldn’t load similar {mode_label}\n\n{error}"))
                .wrap(Wrap { trim: true })
                .style(Style::default().fg(t.colors.fg_primary)),
            content_area,
        );
    } else {
        render_results(frame, state, content_area, popup_area, mode_label);
    }

    // Footer with dynamic Tab hint
    let mut footer_spans = vec![
        Span::styled(" [Esc] ", Style::default().fg(t.colors.shortcut_key)),
        Span::styled("close", Style::default().fg(t.colors.fg_muted)),
    ];

    // Track width before [Tab] to compute click region
    let mut esc_width = " [Esc] close".len() as u16;
    if state.similar.request.error().is_some() && state.similar.source_key.is_some() {
        let retry = "  [F5] retry";
        footer_spans.push(Span::styled(
            retry,
            Style::default().fg(t.colors.shortcut_key),
        ));
        if let Some(regions) = &mut state.hit_regions.borrow_mut().similar_content {
            regions.retry_hint = Some(Rect::new(
                footer_area.x + esc_width.min(footer_area.width),
                footer_area.y,
                (retry.len() as u16).min(footer_area.width.saturating_sub(esc_width)),
                1,
            ));
        }
        esc_width += retry.len() as u16;
    }
    let mut has_tab_hint = false;

    match state.similar.mode {
        SimilarMode::Tracks => {
            if let Some(ref album_title) = state.similar.tab_album_title {
                has_tab_hint = true;
                footer_spans.push(Span::styled(
                    "  [Tab] ",
                    Style::default().fg(t.colors.shortcut_key),
                ));
                footer_spans.push(Span::styled(
                    format!("similar albums to: {}", album_title),
                    Style::default().fg(t.colors.fg_muted),
                ));
            }
        }
        SimilarMode::Albums => {
            // Prefer stored original track title, fall back to current track
            let track_label = if let Some(ref title) = state.similar.tab_track_title {
                Some(title.clone())
            } else {
                state
                    .current_track()
                    .map(|t| format!("{} - {}", t.artist_name(), t.title))
            };
            if let Some(label) = track_label {
                has_tab_hint = true;
                footer_spans.push(Span::styled(
                    "  [Tab] ",
                    Style::default().fg(t.colors.shortcut_key),
                ));
                footer_spans.push(Span::styled(
                    format!("similar tracks to: {}", label),
                    Style::default().fg(t.colors.fg_muted),
                ));
            }
        }
        SimilarMode::Artists => {
            // No Tab cycling for artists mode
        }
    }

    let footer = Paragraph::new(Line::from(footer_spans));
    frame.render_widget(footer, footer_area);

    // Register [Tab] hint click region
    if has_tab_hint {
        let tab_x = footer_area.x + esc_width;
        let tab_width = footer_area.width.saturating_sub(esc_width);
        let tab_rect = Rect::new(tab_x, footer_area.y, tab_width, 1);
        let mut hr = state.hit_regions.borrow_mut();
        if let Some(ref mut regions) = hr.similar_content {
            regions.tab_hint = Some(tab_rect);
        }
    }
}

fn render_results(frame: &mut Frame, state: &AppState, inner: Rect, outer: Rect, kind: &str) {
    use unicode_width::UnicodeWidthStr;
    let t = theme();
    let total = state.similar.item_count();
    if total == 0 {
        frame.render_widget(
            Paragraph::new(format!("No similar {kind} found"))
                .style(Style::default().fg(t.colors.fg_muted))
                .alignment(Alignment::Center),
            inner,
        );
        return;
    }
    let selected = state.list_state.similar_index;
    let visible = usize::from(inner.height) / 2;
    let offset = state
        .scroll
        .similar
        .unwrap_or_else(|| NavigationService::calc_scroll_offset(selected, visible, total));
    let width = usize::from(inner.width.saturating_sub(4));
    let rows = (offset..total).take(visible).map(|index| {
        let (title, suffix, subtitle, artist, artist_key) = match state.similar.mode {
            SimilarMode::Albums => {
                let album = &state.similar.albums[index];
                let artist = album.artist_name();
                (
                    album.title.as_str(),
                    album
                        .year
                        .map(|year| format!("({year})"))
                        .unwrap_or_default(),
                    artist.to_owned(),
                    artist,
                    album.parent_rating_key.as_deref(),
                )
            }
            SimilarMode::Tracks => {
                let track = &state.similar.tracks[index];
                let artist = track.track_artist();
                (
                    track.title.as_str(),
                    format_duration(track.duration_ms()),
                    format!("{artist} — {}", track.album_name()),
                    artist,
                    track.grandparent_rating_key.as_deref(),
                )
            }
            SimilarMode::Artists => {
                let artist = &state.similar.artists[index];
                let genres = artist
                    .genre
                    .iter()
                    .map(|g| g.tag.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                (
                    artist.title.as_str(),
                    String::new(),
                    genres,
                    artist.title.as_str(),
                    Some(artist.rating_key.as_str()),
                )
            }
        };
        let title_width = width.saturating_sub(suffix.width() + usize::from(!suffix.is_empty()));
        let title = truncate_middle(title, title_width);
        let subtitle = truncate_middle(&subtitle, width.saturating_sub(5));
        let y = inner.y + ((index - offset) * 2) as u16;
        let (indent, link_y, text) = if state.similar.mode == SimilarMode::Artists {
            (1, y, &title)
        } else {
            (5, y + 1, &subtitle)
        };
        crate::ui::artist_links::text(
            state,
            Rect::new(
                inner.x + indent,
                link_y,
                inner.width.saturating_sub(indent),
                1,
            ),
            text,
            artist,
            artist_key,
        );
        let heading = if suffix.is_empty() {
            format!(" {title}")
        } else {
            let pad = " ".repeat(title_width.saturating_sub(title.width()));
            format!(" {title}{pad} {suffix}")
        };
        let (fg, secondary, style) = if index == selected {
            (
                t.colors.selection_text,
                t.colors.selection_text,
                t.library_row(index).bg(t.colors.selection_bar_bg),
            )
        } else {
            (t.colors.fg_primary, t.colors.fg_muted, t.library_row(index))
        };
        ListItem::new(vec![
            Line::styled(heading, Style::default().fg(fg)),
            Line::styled(format!("     {subtitle}"), Style::default().fg(secondary)),
        ])
        .style(style)
    });
    frame.render_widget(List::new(rows), inner);
    if total > visible {
        crate::ui::widgets::render_scrollbar(frame, outer, total, visible, offset, None);
        let footer = format!("{}/{}", selected + 1, total);
        let area = Rect::new(
            outer.x + outer.width.saturating_sub(footer.len() as u16 + 2),
            outer.bottom().saturating_sub(1),
            footer.len() as u16 + 1,
            1,
        );
        frame.render_widget(
            Paragraph::new(footer).style(Style::default().fg(t.colors.fg_muted)),
            area,
        );
    }
}
