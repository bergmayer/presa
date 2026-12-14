//! Shared navigation and command policy for application frontends.
use crate::app::action::{Action, BrowseAction, MillerAction};
use crate::app::state::{AllTracksScope, AppState, BrowseCategory, BrowseItem};

/// Inputs to `plan_drill`. The caller (TUI mouse / GUI click) gathers
/// these from the click event and the current state. `activate` is
/// `true` for double-click / Enter-equivalent gestures; the service
/// uses it to distinguish "first click selects" from "second click
/// drills" for non-leaf rows.
pub struct ClickContext {
    pub column_index: usize,
    pub item_index: usize,
    pub activate: bool,
}

/// Select the clicked row and return any actions needed to open its destination.
pub fn plan_drill(state: &mut AppState, ctx: ClickContext) -> Vec<Action> {
    let pane_open = state.track_pane_open;
    let Some(nav) = state.browse_nav_mut() else {
        return vec![];
    };
    let Some(col) = nav.columns.get_mut(ctx.column_index) else {
        return vec![];
    };
    let Some(item) = col.items.get(ctx.item_index) else {
        return vec![];
    };
    let leaf = matches!(
        item,
        BrowseItem::AllTracks { .. }
            | BrowseItem::AllArtists
            | BrowseItem::Compilations
            | BrowseItem::Appearances { .. }
            | BrowseItem::CompilationTracks { .. }
            | BrowseItem::Track { .. }
    );
    let track = matches!(item, BrowseItem::Track { .. });
    col.selected_index = ctx.item_index;
    nav.focused_column = ctx.column_index;
    let open = ctx.activate || pane_open || leaf || nav.columns.len() > ctx.column_index + 1;
    if !ctx.activate {
        nav.truncate_right();
    }
    state.category_column_focused = false;
    if !open {
        return vec![];
    }
    if !ctx.activate && !track {
        state.track_pane_open = false;
        state.track_pane_focused = false;
        state.track_pane_index = 0;
    }
    drill_selection(state, state.browse_category, Drill::Click)
}

/// Close the focused content column. The cat ("section") column is
/// the only un-closable surface — every Miller column, the Folders
/// root, and the track-details pane are closable. The pane closes
/// first if visible (so two Ctrl+W presses tear it down then drop
/// the next column rather than skipping straight to the column
/// underneath). When the last content column closes, focus falls
/// back to the cat col.
pub fn close_focused_browse_column(state: &mut AppState) {
    if crate::app::sonic_details::focused(state) {
        state.sonic_details = None;
        return;
    }
    if state.track_pane_focused {
        state.sonic_details = None;
        state.track_pane_open = false;
        state.track_pane_focused = false;
        state.track_pane_index = 0;
        return;
    }
    if state.tui_sidebar_group.take().is_some() {
        return;
    }
    let index = state
        .browse_nav()
        .map(|nav| nav.focused_column)
        .or_else(|| state.folder_state.as_ref().map(|nav| nav.focused_column));
    if let Some(index) = index {
        close_browse_column_at(state, index);
    }
}

/// Revoke a pending listing whose destination is being abandoned.
pub(crate) fn cancel_folder_listing_from(state: &mut AppState, depth: usize) {
    if state
        .sources
        .folder_listing_column
        .is_some_and(|column| column >= depth)
    {
        state.sources.folder_listing_column = None;
        state.sources.listing = None;
        state.sources.list_id = state.sources.list_id.wrapping_add(1);
        state.library_loading = false;
        if let Some(nav) = &mut state.folder_state {
            nav.loading = false;
        }
    }
}

/// Close the specified column and every column to its right.
pub fn close_browse_column_at(state: &mut AppState, col_idx: usize) {
    state.miller_reveal_right = false;
    state.miller_scroll_manual = false;
    state.tui_column_header = None;
    state.pending_library_details = None;
    if state.browse_category.is_tag_section() {
        state.tag_nav_request_id = state.tag_nav_request_id.wrapping_add(1);
    } else {
        state.artist_nav_request_id = state.artist_nav_request_id.wrapping_add(1);
    }
    if let Some(nav) = state.browse_nav_mut() {
        nav.loading = false;
    }
    state.sources.nav_tasks.remove("artist-browse");
    state.sources.nav_tasks.remove("album-browse");
    use crate::app::state::BrowseCategory;

    if state.browse_category == BrowseCategory::Folders {
        cancel_folder_listing_from(state, col_idx);
        if let Some(fs) = state.folder_state.as_mut() {
            if col_idx == 0 {
                state.folder_state = None;
                state.focus_category_column();
            } else if col_idx < fs.columns.len() {
                fs.columns.truncate(col_idx);
                fs.focused_column = col_idx.saturating_sub(1);
            }
        }
        return;
    }

    let column_offset: usize = state.browse_column_offset();

    let drop_nav = if let Some(nav) = state.browse_nav_mut() {
        if col_idx <= column_offset {
            nav.columns.truncate(column_offset);
            nav.focused_column = column_offset.saturating_sub(1);
            true
        } else if col_idx < nav.columns.len() {
            nav.columns.truncate(col_idx);
            nav.focused_column = col_idx.saturating_sub(1);
            false
        } else {
            false
        }
    } else {
        true
    };

    if drop_nav {
        state.track_pane_open = false;
        state.track_pane_focused = false;
        state.focus_category_column();
    }
}

/// Clicks keep focus on the source row, Enter opens its destination, and moving
/// an existing selection updates its child without opening transient details.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Drill {
    Click,
    Enter,
    FollowSelection,
}

pub(crate) fn drill_selection(
    state: &mut AppState,
    category: BrowseCategory,
    gesture: Drill,
) -> Vec<Action> {
    let Some(nav) = state.navigation_for_category_mut(category) else {
        return vec![];
    };
    let Some(col) = nav.focused() else {
        return vec![];
    };
    let Some(item) = col.selected_item().cloned() else {
        return vec![];
    };
    let replace_child = gesture != Drill::Enter;
    let action = match item {
        BrowseItem::Description { query } => {
            crate::app::sources::audiomuse::Command::RestoreDescription {
                query,
                replace_child,
            }
            .into()
        }
        BrowseItem::Artist { key, title, .. } => {
            state.library.selected_artist_name = title;
            MillerAction::LoadArtistAlbumsForMiller {
                artist_key: key,
                replace_child,
            }
            .into()
        }
        BrowseItem::Album { key, title, .. } => {
            if (category == BrowseCategory::Playlists || category.is_tag_section())
                && let Some(child) =
                    crate::app::handlers::helpers::drill_grouped_album(col, col.selected_index)
            {
                nav.push_column(child);
                return vec![];
            }
            state.library.selected_album_title = title;
            if category.is_tag_section() {
                MillerAction::LoadGenreTracksForMiller {
                    album_key: key,
                    replace_child,
                }
            } else {
                MillerAction::LoadAlbumTracksForMiller {
                    album_key: key,
                    replace_child,
                }
            }
            .into()
        }
        BrowseItem::Track { .. } => {
            if gesture == Drill::Click {
                BrowseAction::OpenTrackDetails.into()
            } else {
                return drill_track(state, replace_child);
            }
        }
        BrowseItem::Playlist { key, .. } => MillerAction::LoadPlaylistTracksForMiller {
            playlist_key: key,
            replace_child,
        }
        .into(),
        BrowseItem::Genre { key, .. } => MillerAction::LoadGenreAlbumsForMiller {
            genre_key: key,
            replace_child,
        }
        .into(),
        BrowseItem::AllTracks { scope, .. } => match scope {
            AllTracksScope::Library => {
                state.library.selected_album_title = "All Tracks".into();
                MillerAction::LoadAllLibraryTracksForMiller { replace_child }
            }
            AllTracksScope::AllCompilations => {
                state.library.selected_album_title = "All Tracks".into();
                MillerAction::LoadAllCompilationTracksForMiller { replace_child }
            }
            AllTracksScope::CompilationsByArtist {
                artist_key,
                artist_name,
            } => MillerAction::LoadCompilationAllTracksForMiller {
                artist_key,
                artist_name,
                replace_child,
            },
            AllTracksScope::Artist {
                artist_key,
                artist_name,
            } => {
                state.library.selected_album_title = format!("All tracks by {artist_name}");
                MillerAction::LoadArtistAllTracksForMiller {
                    artist_key,
                    replace_child,
                }
            }
        }
        .into(),
        BrowseItem::AllArtists => MillerAction::LoadAllAlbumsForMiller { replace_child }.into(),
        BrowseItem::Compilations => {
            MillerAction::LoadCompilationsForMiller { replace_child }.into()
        }
        BrowseItem::Appearances { artist_key } => MillerAction::LoadAppearancesForMiller {
            artist_key,
            replace_child,
        }
        .into(),
        BrowseItem::CompilationTracks {
            artist_key,
            artist_name,
        } => MillerAction::LoadCompilationAlbumsForMiller {
            artist_key,
            artist_name,
            replace_child,
        }
        .into(),
        BrowseItem::ArtistInfo {
            artist_key,
            artist_name,
            ..
        } => {
            if gesture == Drill::FollowSelection {
                return vec![];
            }
            crate::app::action::SearchAction::ShowArtistInfo {
                artist_key,
                artist_name,
            }
            .into()
        }
    };
    vec![action]
}

/// Explicit drill opens the passive track pane, then moves focus into it.
fn drill_track(state: &mut AppState, replace_child: bool) -> Vec<Action> {
    if !replace_child {
        if state.track_pane_open {
            state.track_pane_focused = true;
            state.track_pane_index = 0;
            state.category_column_focused = false;
        } else if state.focused_track().is_some() {
            return vec![BrowseAction::OpenTrackDetails.into()];
        }
    }
    vec![]
}

/// Update the column's selected_index for the filter's target category/column.
pub fn update_filter_column_selection(state: &mut AppState, item_idx: usize) {
    let category = state.list_filter.category;
    let column = state.list_filter.column;

    if category == BrowseCategory::Folders {
        if let Some(col) = state
            .folder_state
            .as_mut()
            .and_then(|nav| nav.columns.get_mut(column))
            && item_idx < col.items.len()
        {
            col.selected_index = item_idx;
        }
    } else if let Some(col) = state
        .navigation_for_category_mut(category)
        .and_then(|nav| nav.columns.get_mut(column))
        && item_idx < col.items.len()
    {
        col.selected_index = item_idx;
    }
}

/// Commit the row visible in the filter. Enter during a pending or empty search
/// must leave the query available for editing.
pub(crate) fn confirm_filter(state: &mut AppState) -> Vec<Action> {
    let filter = &state.list_filter;
    let category = filter.category;
    if !filter.active || category != state.browse_category {
        return vec![];
    }
    let column = filter.column;
    let selection = if category == BrowseCategory::Folders {
        state
            .folder_state
            .as_ref()
            .and_then(|n| n.columns.get(column))
            .map(|c| (c.selected_index, c.items.len()))
    } else {
        state
            .browse_nav()
            .and_then(|n| n.columns.get(column))
            .map(|c| (c.selected_index, c.items.len()))
    };
    let Some((current, len)) = selection else {
        return vec![];
    };
    let index = match &filter.results {
        Some(results) => results.matched_indices.get(filter.selected).copied(),
        None if filter.query.is_empty() => Some(current),
        None => None,
    };
    let Some(index) = index.filter(|i| *i < len) else {
        return vec![];
    };
    update_filter_column_selection(state, index);
    truncate_filter_right_columns(state);
    state.list_filter.deactivate();
    state.miller_scroll_manual = false;
    state.category_column_focused = false;
    state.alphabet_strip_focused = false;
    state.track_pane_focused = false;
    get_filter_drilldown_actions(state)
}

/// Close children only if the filter's column still exists.
pub fn truncate_filter_right_columns(state: &mut AppState) {
    let category = state.list_filter.category;
    let index = state.list_filter.column;
    if category == BrowseCategory::Folders {
        if let Some(nav) = state.folder_state.as_mut()
            && index < nav.columns.len()
        {
            nav.focused_column = index;
            nav.truncate_right();
        }
    } else if let Some(nav) = state.navigation_for_category_mut(category)
        && index < nav.columns.len()
    {
        nav.focused_column = index;
        nav.truncate_right();
    }
}

/// A confirmed filter result opens the selected item's destination.
pub fn get_filter_drilldown_actions(state: &mut AppState) -> Vec<Action> {
    match state.list_filter.category {
        BrowseCategory::Folders => enter_folder(state),
        category => drill_selection(state, category, Drill::Enter),
    }
}

pub(crate) fn enter_folder(state: &mut AppState) -> Vec<Action> {
    use crate::app::action::FolderAction;
    use crate::services::FolderItemType;
    if let Some(ref mut folder_state) = state.folder_state {
        // Check if there's a non-empty column to the right we can move to.
        // Skip empty placeholder columns — they exist only for visual layout
        // and shouldn't intercept navigation.
        let next_col_has_items = folder_state
            .columns
            .get(folder_state.focused_column + 1)
            .is_some_and(|col| !col.items.is_empty());
        if next_col_has_items && folder_state.focus_right() {
            return vec![];
        }

        // Otherwise, load the selected item
        if let Some(item) = folder_state.selected_item().cloned() {
            match item.item_type {
                FolderItemType::Folder => {
                    return vec![
                        FolderAction::NavigateIntoFolder {
                            folder_key: item.key,
                            replace_child: false,
                        }
                        .into(),
                    ];
                }
                FolderItemType::Track => {
                    return vec![BrowseAction::OpenTrackDetails.into()];
                }
            }
        }
    }
    vec![]
}
