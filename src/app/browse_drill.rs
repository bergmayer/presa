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
    // Any click inside a Miller column moves keyboard focus out of
    // the leftmost category column.
    state.category_column_focused = false;

    let pane_open = state.track_pane_open;

    // Selection / focus / truncate, plus a probe of the clicked item
    // type for the click-drill rule. The cloned `BrowseItem` is the
    // payload for the rest of the function so the borrow on `nav`
    // ends before we re-borrow `state` for category-specific work.
    let (item, grouped_album_col, auto_drill) = {
        let Some(nav) = state.browse_nav_mut() else {
            return vec![];
        };
        let had_child = ctx.column_index + 1 < nav.columns.len() || pane_open;
        let Some(col) = nav.columns.get_mut(ctx.column_index) else {
            return vec![];
        };

        // Leaf-style rows (AllTracks / AllArtists / Compilations /
        // CompilationTracks / Track) drill on a single click — they
        // have no further child to navigate to, so the two-step
        // "select then drill" gesture is misleading. Probe before
        // mutating selection so the read uses the click's target.
        let click_drills = matches!(
            col.items.get(ctx.item_index),
            Some(BrowseItem::AllTracks { .. })
                | Some(BrowseItem::AllArtists)
                | Some(BrowseItem::Compilations)
                | Some(BrowseItem::CompilationTracks { .. })
                | Some(BrowseItem::Track { .. })
        );

        col.selected_index = ctx.item_index;
        nav.focused_column = ctx.column_index;

        // Drill triggers:
        //   1. `activate` (double-click / Enter equivalent)
        //   2. `had_child` — something rightward is open
        //   3. `click_drills` — leaf rows always drill on one click
        let auto_drill = !ctx.activate && (had_child || click_drills);

        // Stale rightward columns are truncated on a non-activate
        // click; the drill (if any) repopulates them via the
        // dispatcher.
        if !ctx.activate {
            nav.columns.truncate(ctx.column_index + 1);
        }

        if !ctx.activate && !auto_drill {
            return vec![];
        }

        let item = nav
            .columns
            .get(ctx.column_index)
            .and_then(|c| c.items.get(ctx.item_index))
            .cloned();

        // Grouped playlists already contain the tracks needed for the child column.
        let grouped_album_col = if state.browse_category == BrowseCategory::Playlists {
            state
                .playlist_nav
                .columns
                .get(ctx.column_index)
                .and_then(|c| crate::app::handlers::helpers::drill_grouped_album(c, ctx.item_index))
        } else {
            None
        };

        (item, grouped_album_col, auto_drill)
    };
    let Some(item) = item else { return vec![] };

    // Auto-drilling onto a non-Track row leaves the track-details
    // pane stranded — close it. The Track arm below reopens the
    // pane via OpenTrackDetails.
    if auto_drill && !matches!(item, BrowseItem::Track { .. }) {
        state.track_pane_open = false;
        state.track_pane_focused = false;
        state.track_pane_index = 0;
    }

    // Per-item dispatch. Click drills set `replace_child: true` so
    // the dispatcher replaces the rightward slot in place — the
    // click already moved focus to the clicked column and we don't
    // want push_column to advance focus to the new child.
    match item {
        BrowseItem::Description { query } => vec![
            crate::app::sources::audiomuse::Command::RestoreDescription {
                query,
                replace_child: true,
            }
            .into(),
        ],
        BrowseItem::Artist { key, title, .. } => {
            state.library.selected_artist_name = title;
            vec![
                MillerAction::LoadArtistAlbumsForMiller {
                    artist_key: key,
                    replace_child: true,
                }
                .into(),
            ]
        }
        BrowseItem::Album { key, title, .. } => {
            if let Some(new_col) = grouped_album_col {
                state.playlist_nav.push_column(new_col);
                Vec::new()
            } else {
                state.library.selected_album_title = title;
                // Tag sections share `tag_nav`; their dispatcher
                // pushes onto that nav. Library / Playlists push
                // onto `artist_nav` / `playlist_nav` via
                // `LoadAlbumTracksForMiller`.
                let action = if state.browse_category.is_tag_section() {
                    MillerAction::LoadGenreTracksForMiller {
                        album_key: key,
                        replace_child: true,
                    }
                } else {
                    MillerAction::LoadAlbumTracksForMiller {
                        album_key: key,
                        replace_child: true,
                    }
                };
                vec![action.into()]
            }
        }
        BrowseItem::Track { .. } => {
            // Tracks are leaves: clicking opens the derived
            // track-details pane on the now-focused row. The
            // OpenTrackDetails action carries no payload because
            // the pane reads from `focused_track()`.
            vec![BrowseAction::OpenTrackDetails.into()]
        }
        BrowseItem::Playlist { key, .. } => {
            vec![
                MillerAction::LoadPlaylistTracksForMiller {
                    playlist_key: key,
                    replace_child: true,
                }
                .into(),
            ]
        }
        BrowseItem::Genre { key, .. } => {
            vec![
                MillerAction::LoadGenreAlbumsForMiller {
                    genre_key: key,
                    replace_child: true,
                }
                .into(),
            ]
        }
        BrowseItem::AllTracks { scope, .. } => match scope {
            AllTracksScope::Library => {
                state.library.selected_album_title = "All Tracks".to_string();
                vec![
                    MillerAction::LoadAllLibraryTracksForMiller {
                        replace_child: true,
                    }
                    .into(),
                ]
            }
            AllTracksScope::AllCompilations => {
                state.library.selected_album_title = "All Tracks".to_string();
                vec![
                    MillerAction::LoadAllCompilationTracksForMiller {
                        replace_child: true,
                    }
                    .into(),
                ]
            }
            AllTracksScope::CompilationsByArtist {
                artist_key,
                artist_name,
            } => {
                vec![
                    MillerAction::LoadCompilationAllTracksForMiller {
                        artist_key,
                        artist_name,
                        replace_child: true,
                    }
                    .into(),
                ]
            }
            AllTracksScope::Artist {
                artist_key,
                artist_name,
            } => {
                state.library.selected_album_title = format!("All tracks by {}", artist_name);
                vec![
                    MillerAction::LoadArtistAllTracksForMiller {
                        artist_key,
                        replace_child: true,
                    }
                    .into(),
                ]
            }
        },
        BrowseItem::AllArtists => {
            vec![
                MillerAction::LoadAllAlbumsForMiller {
                    replace_child: true,
                }
                .into(),
            ]
        }
        BrowseItem::Compilations => {
            vec![
                MillerAction::LoadCompilationsForMiller {
                    replace_child: true,
                }
                .into(),
            ]
        }
        BrowseItem::CompilationTracks {
            artist_key,
            artist_name,
        } => {
            vec![
                MillerAction::LoadCompilationAlbumsForMiller {
                    artist_key,
                    artist_name,
                    replace_child: true,
                }
                .into(),
            ]
        }
        BrowseItem::ArtistInfo {
            artist_key,
            artist_name,
            ..
        } => {
            vec![
                crate::app::action::SearchAction::ShowArtistInfo {
                    artist_key,
                    artist_name,
                }
                .into(),
            ]
        }
    }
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

/// Action(s) that drilling into the currently-selected artist_nav row
/// should produce. Used by both the Enter/Right handler AND the
/// auto-drill-on-selection-change path that fires when a child column
/// or the track-details pane is already open. `allow_radio` is true
/// only for the Enter key; selection alone does not open Artist Info.
pub(crate) fn drill_actions_for_focused_artist_item(
    state: &mut AppState,
    allow_radio: bool,
    replace_child: bool,
) -> Vec<Action> {
    use crate::app::state::BrowseItem;
    let Some(item) = state.artist_nav.selected_item().cloned() else {
        return vec![];
    };
    match item {
        BrowseItem::Description { query } => vec![
            crate::app::sources::audiomuse::Command::RestoreDescription {
                query,
                replace_child,
            }
            .into(),
        ],
        BrowseItem::Genre { key, .. } => vec![
            MillerAction::LoadGenreAlbumsForMiller {
                genre_key: key,
                replace_child,
            }
            .into(),
        ],
        BrowseItem::Artist { key, title, .. } => {
            state.library.selected_artist_name = title;
            vec![
                MillerAction::LoadArtistAlbumsForMiller {
                    artist_key: key,
                    replace_child,
                }
                .into(),
            ]
        }
        BrowseItem::Album { key, title, .. } => {
            state.library.selected_album_title = title;
            vec![
                MillerAction::LoadAlbumTracksForMiller {
                    album_key: key,
                    replace_child,
                }
                .into(),
            ]
        }
        BrowseItem::AllArtists => {
            vec![MillerAction::LoadAllAlbumsForMiller { replace_child }.into()]
        }
        BrowseItem::ArtistInfo {
            artist_key,
            artist_name,
            ..
        } if allow_radio => {
            vec![
                crate::app::action::SearchAction::ShowArtistInfo {
                    artist_key,
                    artist_name,
                }
                .into(),
            ]
        }
        BrowseItem::ArtistInfo { .. } => vec![],
        BrowseItem::AllTracks { scope, .. } => {
            use crate::app::state::AllTracksScope;
            match scope {
                AllTracksScope::Library => {
                    state.library.selected_album_title = "All Tracks".to_string();
                    vec![MillerAction::LoadAllLibraryTracksForMiller { replace_child }.into()]
                }
                AllTracksScope::AllCompilations => {
                    state.library.selected_album_title = "All Tracks".to_string();
                    vec![MillerAction::LoadAllCompilationTracksForMiller { replace_child }.into()]
                }
                AllTracksScope::CompilationsByArtist {
                    artist_key,
                    artist_name,
                } => {
                    vec![
                        MillerAction::LoadCompilationAllTracksForMiller {
                            artist_key,
                            artist_name,
                            replace_child,
                        }
                        .into(),
                    ]
                }
                AllTracksScope::Artist {
                    artist_key,
                    artist_name,
                } => {
                    state.library.selected_album_title = format!("All tracks by {}", artist_name);
                    vec![
                        MillerAction::LoadArtistAllTracksForMiller {
                            artist_key,
                            replace_child,
                        }
                        .into(),
                    ]
                }
            }
        }
        BrowseItem::Compilations => {
            vec![MillerAction::LoadCompilationsForMiller { replace_child }.into()]
        }
        BrowseItem::CompilationTracks {
            artist_key,
            artist_name,
        } => {
            vec![
                MillerAction::LoadCompilationAlbumsForMiller {
                    artist_key,
                    artist_name,
                    replace_child,
                }
                .into(),
            ]
        }
        BrowseItem::Track { .. } => {
            // The pane is a passive viewer that follows the focused
            // track automatically. Auto-drill is a no-op (just keep
            // sweeping). On explicit Right/Enter:
            //   - pane closed → open it (focus stays on the tracks
            //     column; pane is just a side viewer)
            //   - pane already open → move focus *into* the pane so
            //     the user can use Up/Down to navigate similar
            //     tracks / Play. Right is the explicit "cross to
            //     the next column" gesture; with the pane already
            //     visible, that next column is the pane itself.
            if replace_child {
                vec![]
            } else if state.track_pane_open {
                state.track_pane_focused = true;
                state.track_pane_index = 0;
                state.category_column_focused = false;
                vec![]
            } else if state.focused_track().is_some() {
                vec![BrowseAction::OpenTrackDetails.into()]
            } else {
                vec![]
            }
        }
        _ => vec![],
    }
}

/// Drill action for the currently-selected genre_nav row.
pub(crate) fn drill_actions_for_focused_genre_item(
    state: &mut AppState,
    replace_child: bool,
) -> Vec<Action> {
    use crate::app::state::BrowseItem;
    let Some(item) = state.tag_nav.selected_item().cloned() else {
        return vec![];
    };
    match item {
        BrowseItem::Genre { key, .. } => {
            vec![
                MillerAction::LoadGenreAlbumsForMiller {
                    genre_key: key,
                    replace_child,
                }
                .into(),
            ]
        }
        BrowseItem::Album { key, title, .. } => {
            if let Some(col) = state.tag_nav.focused()
                && col.grouped_by_album()
                && let Some(new_col) =
                    crate::app::handlers::helpers::drill_grouped_album(col, col.selected_index)
            {
                state.tag_nav.push_column(new_col);
                return vec![];
            }
            state.library.selected_album_title = title;
            vec![
                MillerAction::LoadGenreTracksForMiller {
                    album_key: key,
                    replace_child,
                }
                .into(),
            ]
        }
        BrowseItem::Track { .. } => {
            // See artist drill helper — passive viewer; opens
            // without taking focus, second drill enters the pane.
            if replace_child {
                vec![]
            } else if state.track_pane_open {
                state.track_pane_focused = true;
                state.track_pane_index = 0;
                state.category_column_focused = false;
                vec![]
            } else if state.focused_track().is_some() {
                vec![BrowseAction::OpenTrackDetails.into()]
            } else {
                vec![]
            }
        }
        _ => vec![],
    }
}

/// Drill action for the currently-selected playlist_nav row.
pub(crate) fn drill_actions_for_focused_playlist_item(
    state: &mut AppState,
    replace_child: bool,
) -> Vec<Action> {
    use crate::app::state::BrowseItem;
    let Some(item) = state.playlist_nav.selected_item().cloned() else {
        return vec![];
    };
    match item {
        BrowseItem::Playlist { key, .. } => {
            vec![
                MillerAction::LoadPlaylistTracksForMiller {
                    playlist_key: key,
                    replace_child,
                }
                .into(),
            ]
        }
        BrowseItem::Album { key, title, .. } => {
            if let Some(col) = state.playlist_nav.focused()
                && col.grouped_by_album()
                && let Some(new_col) =
                    crate::app::handlers::helpers::drill_grouped_album(col, col.selected_index)
            {
                state.playlist_nav.push_column(new_col);
                return vec![];
            }
            state.library.selected_album_title = title;
            vec![
                MillerAction::LoadAlbumTracksForMiller {
                    album_key: key,
                    replace_child,
                }
                .into(),
            ]
        }
        BrowseItem::Track { .. } => {
            // See artist drill helper — passive viewer; opens
            // without taking focus, second drill enters the pane.
            if replace_child {
                vec![]
            } else if state.track_pane_open {
                state.track_pane_focused = true;
                state.track_pane_index = 0;
                state.category_column_focused = false;
                vec![]
            } else if state.focused_track().is_some() {
                vec![BrowseAction::OpenTrackDetails.into()]
            } else {
                vec![]
            }
        }
        _ => vec![],
    }
}

/// Update the column's selected_index for the filter's target category/column.
pub fn update_filter_column_selection(state: &mut AppState, item_idx: usize) {
    let category = state.list_filter.category;
    let column = state.list_filter.column;

    match category {
        BrowseCategory::Library => {
            if let Some(col) = state.artist_nav.columns.get_mut(column) {
                col.selected_index = item_idx;
            }
        }
        BrowseCategory::Playlists => {
            if let Some(col) = state.playlist_nav.columns.get_mut(column) {
                col.selected_index = item_idx;
            }
        }
        BrowseCategory::Folders => {
            if let Some(ref mut folder_state) = state.folder_state
                && let Some(col) = folder_state.columns.get_mut(column)
            {
                col.selected_index = item_idx;
            }
        }
        cat if cat.is_tag_section() => {
            if let Some(col) = state.tag_nav.columns.get_mut(column) {
                col.selected_index = item_idx;
            }
        }
        _ => {}
    }
}

/// Truncate columns to the right of the filter's target column and move focus there.
/// Call this when the filter query or selection changes to remove stale drill-down columns.
pub fn truncate_filter_right_columns(state: &mut AppState) {
    let column = state.list_filter.column;

    match state.list_filter.category {
        BrowseCategory::Library => {
            state.artist_nav.columns.truncate(column + 1);
            state.artist_nav.focused_column = column;
        }
        BrowseCategory::Playlists => {
            state.playlist_nav.columns.truncate(column + 1);
            state.playlist_nav.focused_column = column;
        }
        BrowseCategory::Folders => {
            if let Some(ref mut fs) = state.folder_state {
                fs.columns.truncate(column + 1);
                fs.focused_column = column;
            }
        }
        cat if cat.is_tag_section() => {
            state.tag_nav.columns.truncate(column + 1);
            state.tag_nav.focused_column = column;
        }
        _ => {}
    }
}

/// Get the drill-down actions for the selected filtered item.
/// This simulates pressing Enter on the selected item to drill into it.
pub fn get_filter_drilldown_actions(state: &mut AppState) -> Vec<Action> {
    let category = state.list_filter.category;

    // Bypass `handle_*_browse_keys` and call the per-category drill
    // helpers directly. The wrapping `handle_*_browse_keys` paths
    // run extra logic — `intercept_play_row` (so a synthetic
    // play-row column absorbs Enter as "play whole album"),
    // `had_open_dependent` (auto-drill bookkeeping for active
    // child columns), Backspace/Left back-out, alphabet jumps —
    // none of which apply to "the user just confirmed a filter
    // match". Skipping the wrapper guarantees Filter + Enter
    // produces exactly the drill action the highlighted row's
    // type calls for, regardless of cursor state.
    //
    // Folders still routes through `handle_folder_browse_keys`
    // because its drill logic lives inline in that function
    // rather than in a standalone helper.
    match category {
        BrowseCategory::Library => drill_actions_for_focused_artist_item(state, true, false),
        BrowseCategory::Playlists => drill_actions_for_focused_playlist_item(state, false),
        cat if cat.is_tag_section() => drill_actions_for_focused_genre_item(state, false),
        BrowseCategory::Folders => enter_folder(state),
        _ => vec![],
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
