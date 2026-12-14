//! Shared browse summaries and queue controls. The terminal adapter also
//! supplies per-frame geometry for pointer and keyboard navigation.

#[cfg(feature = "terminal-ui")]
mod terminal;
#[cfg(feature = "terminal-ui")]
pub use terminal::*;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NpSidebarButton {
    AutoMix,
    Shuffle,
    Repeat,
    Twins,
    Twofer,
    Stretch,
    Doppelganger,
    OppositeDay,
    Enemies,
    Save,
    Undo,
    ClearQueue,
}

impl NpSidebarButton {
    pub fn label(self) -> &'static str {
        match self {
            Self::AutoMix => "Auto-Mix",
            Self::Shuffle => "Shuffle",
            Self::Repeat => "Repeat",
            Self::Twins => "Twins",
            Self::Twofer => "Twofer",
            Self::Stretch => "Stretch",
            Self::Doppelganger => "Doppelganger",
            Self::OppositeDay => "Opposite Day",
            Self::Enemies => "Enemies",
            Self::Save => "Save queue as playlist",
            Self::Undo => "Undo queue edit",
            Self::ClearQueue => "Clear Queue",
        }
    }
}

/// Canonical item-count wording for library summaries.
pub fn item_count_label(count: usize) -> String {
    format!("{count} {}", if count == 1 { "item" } else { "items" })
}

impl super::AppState {
    /// Visible item count for the current library destination.
    pub fn browse_item_count(&self) -> Option<usize> {
        use super::state::{TuiWorkspace, View};
        if self.view == View::NowPlaying
            || (self.view == View::Queue && self.tui_queue_workspace == TuiWorkspace::NowPlaying)
        {
            return None;
        }
        let (column, length) = self
            .browse_nav()
            .and_then(|nav| {
                nav.columns
                    .get(nav.focused_column)
                    .map(|column| (nav.focused_column, column.items.len()))
            })
            .or_else(|| {
                self.folder_state.as_ref().and_then(|nav| {
                    nav.columns
                        .get(nav.focused_column)
                        .map(|column| (nav.focused_column, column.items.len()))
                })
            })?;
        Some(
            self.list_filter
                .results
                .as_ref()
                .filter(|_| {
                    !self.list_filter.query.is_empty()
                        && self.list_filter.category == self.browse_category
                        && self.list_filter.column == column
                })
                .map_or(length, |results| results.matched_indices.len()),
        )
    }

    /// Current count, including saved-audio size in the Downloads destination.
    pub fn browse_item_summary(&self) -> Option<String> {
        self.browse_item_count().map(|count| {
            if self.desktop_library_root == super::state::LibraryRoot::Downloads {
                super::downloads::summary(self, count)
            } else {
                item_count_label(count)
            }
        })
    }
}

use crate::app::state::{AppState, BrowseItem, BrowseNavigationState};

#[cfg(any(feature = "desktop", feature = "mobile"))]
pub(crate) fn track_subtitle(artist: Option<&str>, duration_ms: u64) -> String {
    let duration = crate::util::format_duration(duration_ms);
    match artist.filter(|name| !name.trim().is_empty()) {
        Some(name) => format!("{name} · {duration}"),
        None => duration,
    }
}

pub fn is_two_row_browse_column(
    state: &AppState,
    col: &crate::app::state::BrowseColumn,
    col_idx: usize,
    nav: &BrowseNavigationState,
) -> bool {
    let first_is_track = col
        .items
        .first()
        .is_some_and(|item| matches!(item, BrowseItem::Track { .. }));
    let first_is_album = col
        .items
        .first()
        .is_some_and(|item| matches!(item, BrowseItem::Album { .. }));

    if first_is_track {
        if matches!(
            col.play_all_row,
            Some(crate::app::state::PlayAllRow::Album { .. })
        ) {
            return !col.has_uniform_album_credit();
        }
        return state.is_special_track_column(nav, col_idx);
    }

    // Album columns in "All Artists" mode
    if first_is_album
        && nav
            .columns
            .first()
            .and_then(|c| c.selected_item())
            .is_some_and(|item| matches!(item, BrowseItem::AllArtists))
    {
        return true;
    }

    // Genre/mood album columns
    if first_is_album && state.browse_category.is_tag_section() {
        return true;
    }

    if first_is_album && col.grouped_by_album() {
        return true;
    }

    false
}

/// Logical points from the top of the content viewport to a desktop dialog.
pub const DIALOG_TOP: f32 = 45.;

pub fn search_window_size(query: &str, has_rows: bool) -> (f32, f32) {
    let height = if has_rows {
        460.
    } else if !query.trim().is_empty() {
        260.
    } else {
        220.
    };
    (560., height)
}
/// Count total selectable items in the current search list.
pub fn search_result_count(state: &super::AppState) -> usize {
    if state.search.query.is_empty() {
        return state.search.recent.len();
    }
    let results = match &state.search.results {
        Some(r) => r,
        None => return 0,
    };

    results.total_count()
}
