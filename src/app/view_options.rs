//! Shared View Options labels, control semantics and checked state.
use super::{Action, AppState, action::SettingsAction, state::*};

/// Mutually exclusive sorting choices and independent view switches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Radio,
    Checkbox,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Sort,
    View,
}

impl Group {
    pub fn label(self) -> &'static str {
        match self {
            Self::Sort => "Sort Options",
            Self::View => "View Options",
        }
    }
}

pub fn group(option: SortPopupOption) -> Group {
    match option {
        SortPopupOption::SortMode(_) | SortPopupOption::Direction => Group::Sort,
        SortPopupOption::AlbumGrid
        | SortPopupOption::AlbumList
        | SortPopupOption::GroupByAlbum
        | SortPopupOption::Artwork
        | SortPopupOption::CompilationOnlyArtists
        | SortPopupOption::ShowAllArtists => Group::View,
    }
}

/// One order for column popovers, native menus and the terminal palette.
pub fn order(option: SortPopupOption) -> usize {
    use ColumnSortMode::*;
    use SortPopupOption::*;
    match option {
        SortMode(Default) => 0,
        SortMode(ByDateAdded) => 1,
        SortMode(ByLastPlayed) => 2,
        SortMode(ByTitle) => 3,
        SortMode(ByArtist) => 4,
        SortMode(ByAlbum) => 5,
        SortMode(ByDuration) => 6,
        SortMode(Shuffled) => 7,
        Direction => 8,
        AlbumGrid => 9,
        AlbumList => 10,
        GroupByAlbum => 11,
        Artwork => 12,
        CompilationOnlyArtists => 13,
        ShowAllArtists => 14,
    }
}

/// One option retains its semantic identity across frontend layouts.
pub struct Choice {
    pub id: SortPopupOption,
    pub label: &'static str,
    pub kind: Kind,
    pub checked: bool,
}

pub const WINDOW_WIDTH: f32 = 540.;
pub const WINDOW_HEIGHT: f32 = 420.;

pub fn open_for_input() -> Vec<super::Action> {
    vec![super::action::SearchAction::OpenSortPopup.into()]
}

pub fn for_column(state: &AppState, index: usize) -> Option<SortPopupState> {
    let column = state.browse_nav()?.columns.get(index)?;
    let mut popup = SortPopupState::new(
        index,
        column.title.clone(),
        state.column_options_type(index)?,
        column.sort_mode,
        column.artwork_visible,
        state.browse_category == BrowseCategory::Playlists,
    );
    if super::downloads::is_root_column(state, index) {
        popup.is_downloads = true;
        popup.rebuild_options(column.sort_mode);
    }
    popup.artist_compilation = column.compilation_artist.is_some();
    if popup.artist_compilation {
        popup.rebuild_options(column.sort_mode);
    }
    Some(popup)
}

pub const REFRESH_ARTIST_LABEL: &str = "Refresh from Server";

pub fn artist_refresh(state: &AppState, index: usize) -> Option<Action> {
    state.sources.active.navidrome()?;
    if state.downloads.is_offline()
        || !matches!(
            state.library.catalog_loading,
            super::catalog_loading::State::Ready
        )
    {
        return None;
    }
    let column = state.browse_nav()?.columns.get(index)?;
    let (key, name) = column.items.iter().find_map(|item| match item {
        BrowseItem::AllTracks {
            scope:
                AllTracksScope::Artist {
                    artist_key,
                    artist_name,
                },
            ..
        } => Some((artist_key, artist_name)),
        _ => None,
    })?;
    Some(
        super::sources::navidrome::NavAction::RefreshArtist {
            key: key.clone(),
            name: name.clone(),
        }
        .into(),
    )
}

pub(crate) fn command_option(command: &PaletteCommandKind) -> Option<SortPopupOption> {
    use PaletteCommandKind::*;
    Some(match command {
        ApplySort(mode) => SortPopupOption::SortMode(*mode),
        SetAlbumLayout(true) => SortPopupOption::AlbumGrid,
        SetAlbumLayout(false) => SortPopupOption::AlbumList,
        ReverseSort => SortPopupOption::Direction,
        ToggleArtwork => SortPopupOption::Artwork,
        ToggleGroupByAlbum => SortPopupOption::GroupByAlbum,
        ToggleCompilationArtists => SortPopupOption::CompilationOnlyArtists,
        ToggleAllArtists => SortPopupOption::ShowAllArtists,
        _ => return None,
    })
}

/// Apply the choice to the column displayed by the requesting frontend.
pub fn apply(state: &mut AppState, col_idx: usize, option: SortPopupOption) -> Vec<Action> {
    match option {
        SortPopupOption::SortMode(mode) => apply_sort_mode(state, col_idx, mode),
        SortPopupOption::Direction => toggle_sort_direction(state, col_idx),
        SortPopupOption::Artwork => toggle_artwork(state, col_idx),
        SortPopupOption::AlbumGrid | SortPopupOption::AlbumList => {
            vec![crate::app::view_options::set_layout(
                state,
                col_idx,
                option == SortPopupOption::AlbumGrid,
            )]
        }
        SortPopupOption::GroupByAlbum => toggle_group_by_album(state, col_idx),
        SortPopupOption::ShowAllArtists => {
            crate::app::view_options::toggle_all_artists(state, col_idx)
        }
        SortPopupOption::CompilationOnlyArtists => {
            vec![
                SettingsAction::SetShowCompilationOnlyArtists(!state.show_compilation_only_artists)
                    .into(),
            ]
        }
    }
}

/// Apply a sort mode to the column and update the popup.
pub fn apply_sort_mode(state: &mut AppState, col_idx: usize, mode: ColumnSortMode) -> Vec<Action> {
    let downloads = crate::app::downloads::is_root_column(state, col_idx);
    let state_download_grouping = state.downloads.group_by_album;
    let nav = match state.browse_nav_mut() {
        Some(n) => n,
        None => return vec![],
    };

    let col = match nav.columns.get_mut(col_idx) {
        Some(c) => c,
        None => return vec![],
    };

    if col.has_album_details()
        || (mode == ColumnSortMode::ByDateAdded && col.date_added_order.is_none())
        || (mode == ColumnSortMode::ByLastPlayed && col.last_played_order.is_none())
    {
        return vec![];
    }

    col.end_playlist_editing();
    let regroup = col.grouped_by_album() || (downloads && state_download_grouping);
    if col.grouped_by_album() {
        col.ungroup_by_album();
    }

    // First restore to original if we have originals and switching to non-shuffle mode
    if col.has_originals() && mode != ColumnSortMode::Shuffled {
        col.unshuffle();
    }

    // Apply the requested sort
    col.apply_sort(mode);
    if regroup {
        col.group_by_album();
    }

    // Truncate columns to the right after sort change
    nav.columns.truncate(col_idx + 1);
    if nav.focused_column > col_idx {
        nav.focused_column = col_idx;
    }

    // Rebuild popup options with the actual active mode
    if let Some(popup) = state.popups.sort_mut() {
        popup.rebuild_options(mode);
    }

    remember_dated_album_sort(state, col_idx)
        .into_iter()
        .collect()
}

/// Toggle sort direction for the current column.
/// Reverses the non-pinned items/tracks and flips the ascending flag.
pub fn toggle_sort_direction(state: &mut AppState, col_idx: usize) -> Vec<Action> {
    let nav = match state.browse_nav_mut() {
        Some(n) => n,
        None => return vec![],
    };

    if let Some(col) = nav.columns.get_mut(col_idx) {
        if col.has_album_details() {
            return vec![];
        }
        col.end_playlist_editing();
        let regroup = col.grouped_by_album();
        if regroup {
            col.ungroup_by_album();
        }
        col.save_originals();
        col.sort_ascending = !col.sort_ascending;
        // Actually reverse the items (skip pinned items at the start)
        let start = col.pinned_count();
        col.alphabet.take();
        col.items[start..].reverse();
        if start < col.tracks.len() {
            std::sync::Arc::make_mut(&mut col.tracks)[start..].reverse();
        }
        col.selected_index = start; // reset selection to top of sortable items
        if regroup {
            col.group_by_album();
        }

        // Truncate child columns since order changed
        nav.columns.truncate(col_idx + 1);
        if nav.focused_column > col_idx {
            nav.focused_column = col_idx;
        }
    }

    remember_dated_album_sort(state, col_idx)
        .into_iter()
        .collect()
}

fn remember_dated_album_sort(state: &AppState, index: usize) -> Option<Action> {
    let kind = state.column_options_type(index)?;
    if !matches!(
        kind,
        SortColumnType::PlayedAlbums | SortColumnType::RecentAlbums
    ) {
        return None;
    }
    let column = state.browse_nav()?.columns.get(index)?;
    Some(
        SettingsAction::RememberDatedAlbumSort {
            kind,
            mode: column.sort_mode,
            ascending: column.sort_ascending,
        }
        .into(),
    )
}

/// Toggle group-by-album for a playlist track column.
pub fn toggle_group_by_album(state: &mut AppState, col_idx: usize) -> Vec<Action> {
    use crate::app::state::SortColumnType;

    if crate::app::downloads::is_root_column(state, col_idx) {
        let actions = crate::app::downloads::toggle_grouping(state);
        if state.popups.sort().is_some()
            && let Some(popup) = crate::app::view_options::for_column(state, col_idx)
        {
            state.popups.set_sort(Some(popup));
        }
        return actions;
    }

    let nav = match state.browse_nav_mut() {
        Some(n) => n,
        None => return vec![],
    };

    let (now_grouped, sort_mode, persist_state) = if let Some(col) = nav.columns.get_mut(col_idx) {
        col.end_playlist_editing();
        if col.grouped_by_album() {
            col.ungroup_by_album();
        } else {
            col.group_by_album();
        }
        let now_grouped = col.grouped_by_album();
        let sort_mode = col.sort_mode;
        let persist = match &col.play_all_row {
            Some(crate::app::state::PlayAllRow::Playlist { rating_key, .. }) => {
                Some((rating_key.clone(), now_grouped))
            }
            _ => None,
        };
        (now_grouped, sort_mode, persist)
    } else {
        return vec![];
    };
    nav.columns.truncate(col_idx + 1);
    if nav.focused_column > col_idx {
        nav.focused_column = col_idx;
    }

    // Rebuild popup options: column is now album-type or all-tracks-type
    if let Some(popup) = state.popups.sort_mut() {
        popup.column_type = if now_grouped {
            SortColumnType::Album
        } else {
            SortColumnType::AllTracks
        };
        popup.rebuild_options(sort_mode);
    }

    let mut actions = Vec::new();
    if let Some((playlist_key, group)) = persist_state
        && let Some(library_key) = state.active_library.clone()
    {
        actions.push(
            crate::app::action::SettingsAction::SavePlaylistView {
                library_key,
                playlist_key,
                view: crate::config::settings::PlaylistView {
                    group_by_album: group,
                },
            }
            .into(),
        );
    }
    actions
}

/// Toggle artwork visibility for a library column.
/// Retain visibility for this column type in the active library.
///
/// Enabling artwork requests every row so grouped playlist artwork is
/// available beyond the current viewport.
pub fn toggle_artwork(state: &mut AppState, col_idx: usize) -> Vec<Action> {
    let column_key = state.column_artwork_key(col_idx);
    let new_visible = {
        let nav = match state.browse_nav_mut() {
            Some(n) => n,
            None => return vec![],
        };

        if let Some(col) = nav.columns.get_mut(col_idx) {
            col.artwork_visible = !col.artwork_visible;
            col.artwork_visible
        } else {
            return vec![];
        }
    };

    let mut actions: Vec<Action> = Vec::new();
    if let Some(library_key) = state.active_library.clone() {
        actions.push(
            SettingsAction::SaveColumnArtwork {
                library_key,
                column_key,
                visible: new_visible,
            }
            .into(),
        );
    }

    // Eager-load every row's artwork for the column we just turned
    // ON. The viewport-window loader runs on scroll for cheap, but a
    // user explicitly enabling art expects the whole list to show
    // covers (especially for grouped-by-album playlists).
    if new_visible && let Some(nav) = state.browse_nav() {
        let batch = crate::app::handlers::dispatch_miller::collect_all_art_to_load(
            nav.columns.get(col_idx),
            &state.artwork.grid_cache,
            &state.artwork.grid_pending,
        );
        if !batch.is_empty() {
            actions.push(crate::app::action::SystemAction::LoadAlbumArt(batch).into());
        }
    }

    actions
}

/// Project the same choices and ordering for terminal and native View Options.
pub fn choices(state: &AppState, popup: &SortPopupState) -> Vec<Choice> {
    popup
        .options
        .iter()
        .copied()
        .map(|id| {
            let label = match id {
                SortPopupOption::SortMode(mode) => match mode {
                    ColumnSortMode::Default => popup.default_label,
                    ColumnSortMode::ByArtist => "By artist",
                    ColumnSortMode::ByAlbum => "By album",
                    ColumnSortMode::ByTitle => "By title",
                    ColumnSortMode::ByDuration => "By duration",
                    ColumnSortMode::ByDateAdded => "Date added",
                    ColumnSortMode::ByLastPlayed => "Last played",
                    ColumnSortMode::Shuffled => "Shuffled",
                },
                SortPopupOption::Direction => "Reverse order",
                SortPopupOption::Artwork => "Show artwork",
                SortPopupOption::AlbumGrid => "Grid",
                SortPopupOption::AlbumList => "List",
                SortPopupOption::GroupByAlbum => "Group by album",
                SortPopupOption::ShowAllArtists => "Show All Artists",
                SortPopupOption::CompilationOnlyArtists => {
                    "Exclude compilation-only and guest artists"
                }
            };
            let kind = if matches!(
                id,
                SortPopupOption::SortMode(_)
                    | SortPopupOption::AlbumGrid
                    | SortPopupOption::AlbumList
            ) {
                Kind::Radio
            } else {
                Kind::Checkbox
            };
            let checked = if popup.is_downloads && id == SortPopupOption::GroupByAlbum {
                state.downloads.group_by_album
            } else {
                is_checked(state, Some(popup.column_idx), id)
            };
            Choice {
                id,
                label,
                kind,
                checked,
            }
        })
        .collect()
}

/// Checked state shared by a column popover and the native View menu.
pub fn is_checked(state: &AppState, index: Option<usize>, id: SortPopupOption) -> bool {
    let column = index.and_then(|index| state.browse_nav()?.columns.get(index));
    match id {
        SortPopupOption::CompilationOnlyArtists => !state.show_compilation_only_artists,
        SortPopupOption::ShowAllArtists => column.is_some_and(|c| c.show_all_artists),
        SortPopupOption::AlbumGrid | SortPopupOption::AlbumList => {
            let grid = index
                .and_then(|index| state.column_options_type(index))
                .map_or(state.album_grid, |kind| grid_for_type(state, kind));
            grid == (id == SortPopupOption::AlbumGrid)
        }
        _ => column.is_some_and(|column| match id {
            SortPopupOption::SortMode(mode) => column.sort_mode == mode,
            SortPopupOption::Direction => {
                if column.sort_mode.newest_first() {
                    column.sort_ascending
                } else {
                    !column.sort_ascending
                }
            }
            SortPopupOption::Artwork => column.artwork_visible,
            SortPopupOption::GroupByAlbum => column.grouped_by_album(),
            SortPopupOption::ShowAllArtists
            | SortPopupOption::CompilationOnlyArtists
            | SortPopupOption::AlbumList
            | SortPopupOption::AlbumGrid => false,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reset_restores_playlist_order_after_sorting_and_grouping() {
        use crate::app::view_options::apply_sort_mode;
        let mut state = AppState::new();
        state.browse_category = BrowseCategory::Playlists;
        let tracks = ["Zebra", "Apple"].map(|title| crate::library::models::Track {
            title: title.into(),
            rating_key: title.into(),
            ..Default::default()
        });
        let column = BrowseColumn::new_with_tracks(
            "Playlist",
            BrowseItem::from_tracks(&tracks),
            Vec::from(tracks),
        );
        state.playlist_nav.columns.push(column);
        apply_sort_mode(&mut state, 0, ColumnSortMode::ByTitle);
        apply_sort_mode(&mut state, 0, ColumnSortMode::Shuffled);
        state.playlist_nav.columns[0].group_by_album();

        reset_open_columns(&mut state);

        let column = &state.playlist_nav.columns[0];
        assert!(!column.grouped_by_album());
        assert_eq!(column.sort_mode, ColumnSortMode::Default);
        assert_eq!(column.items[0].title(), "Zebra");
    }

    #[test]
    fn compilation_show_all_artists_updates_the_open_track_list() {
        use crate::library::models::Track;
        let mut state = AppState::new();
        let mut parent = BrowseColumn::new(
            "Compilations",
            vec![BrowseItem::AllTracks {
                scope: AllTracksScope::CompilationsByArtist {
                    artist_key: "a".into(),
                    artist_name: "Artist".into(),
                },
                thumb: None,
            }],
        );
        parent.compilation_artist = Some("Artist".into());
        let mut child = BrowseColumn::new("All Tracks", vec![]);
        child.compilation_artist = parent.compilation_artist.clone();
        let make_track = |key: &str, artist: &str| Track {
            rating_key: key.into(),
            original_title: Some(artist.into()),
            ..Default::default()
        };
        set_compilation_tracks(
            &mut child,
            vec![make_track("one", "Artist"), make_track("two", "Other")],
        );
        state.artist_nav.columns = vec![parent, child];
        assert_eq!(state.artist_nav.columns[1].tracks.len(), 1);
        assert!(
            for_column(&state, 1)
                .unwrap()
                .options
                .contains(&SortPopupOption::ShowAllArtists)
        );
        toggle_all_artists(&mut state, 0);
        assert_eq!(state.artist_nav.columns[1].tracks.len(), 2);
        assert!(is_checked(&state, Some(1), SortPopupOption::ShowAllArtists));
        toggle_all_artists(&mut state, 1);
        assert_eq!(state.artist_nav.columns[1].tracks[0].rating_key, "one");
    }

    #[test]
    fn artist_layout_and_artwork_are_independent_options() {
        let mut state = AppState::new();
        let mut column = BrowseColumn::new(
            "Artists",
            vec![BrowseItem::Artist {
                key: "artist".into(),
                title: "Artist".into(),
                thumb: Some("portrait".into()),
                is_placeholder: false,
            }],
        );
        state.initialize_column_artwork(&mut column);
        state.artist_nav.columns = vec![column];
        let popup = for_column(&state, 0).unwrap();
        assert!(popup.options.contains(&SortPopupOption::Artwork));
        assert!(popup.options.contains(&SortPopupOption::AlbumGrid));
        assert!(!library_grid(&state, 0));
        assert!(!state.artist_nav.columns[0].artwork_visible);
        assert!(matches!(
            set_layout(&state, 0, true),
            super::super::Action::Settings(super::super::action::SettingsAction::SetArtistGrid(
                true
            ))
        ));
        state.artist_grid = true;
        assert!(library_grid(&state, 0));
        assert!(!state.artist_nav.columns[0].artwork_visible);
    }

    #[test]
    fn last_played_restores_provider_order_and_is_specific_to_recently_played() {
        use crate::app::view_options::{apply_sort_mode, toggle_sort_direction};
        let mut state = AppState::new();
        let albums = ["Zulu", "Alpha", "Middle"]
            .map(|name| BrowseItem::Album {
                key: name.into(),
                title: name.into(),
                artist: "Artist".into(),
                year: None,
                thumb: None,
                is_placeholder: false,
            })
            .to_vec();
        let mut column = BrowseColumn::new("Recently played albums", albums);
        column.last_played_order = Some(vec!["Middle".into(), "Zulu".into(), "Alpha".into()]);
        state.artist_nav.columns = vec![column];
        apply_sort_mode(&mut state, 0, ColumnSortMode::ByTitle);
        apply_sort_mode(&mut state, 0, ColumnSortMode::ByLastPlayed);
        let popup = for_column(&state, 0).unwrap();
        let entries = choices(&state, &popup);
        assert_eq!(entries[0].label, "Last played");
        assert!(entries[0].checked);
        assert!(
            !entries
                .iter()
                .find(|c| c.id == SortPopupOption::Direction)
                .unwrap()
                .checked
        );
        assert!(entries.windows(2).all(|w| order(w[0].id) < order(w[1].id)));
        assert_eq!(state.artist_nav.columns[0].items[0].title(), "Middle");
        toggle_sort_direction(&mut state, 0);
        assert_eq!(state.artist_nav.columns[0].items[0].title(), "Alpha");
        state.artist_nav.columns[0].last_played_order = None;
        assert!(
            !for_column(&state, 0)
                .unwrap()
                .options
                .contains(&SortPopupOption::SortMode(ColumnSortMode::ByLastPlayed))
        );
    }

    #[test]
    fn legacy_album_display_defaults_to_grid_and_an_explicit_list_round_trips() {
        use crate::config::{AlbumLayout, Config};
        let mut config: Config =
            toml::from_str("[ui]\nalbum_grid = false\ndesktop_large_album_covers = true").unwrap();
        assert_eq!(config.ui.album_layout, AlbumLayout::Grid);
        config.ui.album_layout = AlbumLayout::List;
        let saved = toml::to_string(&config).unwrap();
        assert_eq!(
            toml::from_str::<Config>(&saved).unwrap().ui.album_layout,
            AlbumLayout::List
        );
    }

    #[test]
    fn album_track_order_survives_direct_sort_commands() {
        use crate::app::view_options::{apply_sort_mode, toggle_sort_direction};
        let mut state = AppState::new();
        let tracks = ["Overture", "Finale"]
            .map(|title| crate::library::models::Track {
                title: title.into(),
                rating_key: title.into(),
                ..Default::default()
            })
            .to_vec();
        let mut column =
            BrowseColumn::new_with_tracks("Tracks", BrowseItem::from_tracks(&tracks), tracks);
        column.play_all_row = Some(PlayAllRow::Album {
            rating_key: "album".into(),
            title: "Album".into(),
        });
        state.artist_nav.columns = vec![column];
        assert!(for_column(&state, 0).is_none());
        apply_sort_mode(&mut state, 0, ColumnSortMode::ByTitle);
        toggle_sort_direction(&mut state, 0);
        let column = &state.artist_nav.columns[0];
        assert_eq!(column.sort_mode, ColumnSortMode::Default);
        assert!(column.sort_ascending);
        assert_eq!(column.tracks[0].title, "Overture");
        assert_eq!(column.items[1].title(), "Finale");
    }

    #[cfg(feature = "terminal-ui")]
    #[test]
    fn selecting_list_switches_the_default_album_grid() {
        let mut state = AppState::new();
        let mut popup = SortPopupState::new(
            0,
            "Albums".into(),
            SortColumnType::Album,
            ColumnSortMode::Default,
            true,
            false,
        );
        popup.selected_index = popup
            .options
            .iter()
            .position(|option| *option == SortPopupOption::AlbumList)
            .unwrap();
        assert!(
            !choices(&state, &popup)
                .iter()
                .find(|choice| choice.id == SortPopupOption::AlbumList)
                .unwrap()
                .checked
        );
        state.popups.set_sort(Some(popup));
        let actions = crate::app::handlers::key_input::handle_key(
            crossterm::event::KeyEvent::new(
                crossterm::event::KeyCode::Enter,
                crossterm::event::KeyModifiers::NONE,
            ),
            &mut state,
            &crate::config::Config::default(),
        );
        assert!(matches!(
            actions.as_slice(),
            [crate::app::Action::Settings(
                crate::app::action::SettingsAction::SetAlbumGrid(false)
            )]
        ));
    }
}

/// Display positions before the first cover are full-width navigation rows.
#[derive(Clone, Copy)]
pub struct AlbumGrid {
    pub first: usize,
    pub columns: usize,
}
impl AlbumGrid {
    /// Adjacent tile in the same row, or the closest tile in the next row.
    pub fn neighbor(
        self,
        position: usize,
        count: usize,
        horizontal: i8,
        vertical: i8,
    ) -> Option<usize> {
        if position >= count {
            return None;
        }
        let band = self.band(position);
        if horizontal != 0 {
            let next = position.checked_add_signed(isize::from(horizontal))?;
            return (next < count && self.band(next) == band).then_some(next);
        }
        let next = band.checked_add_signed(isize::from(vertical))?;
        if next > self.band(count - 1) {
            return None;
        }
        Some(
            (self.start(next) + (position - self.start(band)))
                .min(self.start(next + 1) - 1)
                .min(count - 1),
        )
    }
    pub fn band(self, position: usize) -> usize {
        position.min(self.first) + position.saturating_sub(self.first) / self.columns
    }
    pub fn start(self, band: usize) -> usize {
        band.min(self.first) + band.saturating_sub(self.first) * self.columns
    }
}
fn grid_for_type(state: &AppState, kind: SortColumnType) -> bool {
    kind.supports_grid()
        && state
            .column_grids
            .get(kind.preference_key())
            .copied()
            .unwrap_or(if kind == SortColumnType::Artist {
                state.artist_grid
            } else {
                state.album_grid
            })
}

pub fn album_grid(state: &AppState, index: usize) -> bool {
    state
        .column_options_type(index)
        .is_some_and(|kind| kind.is_album() && grid_for_type(state, kind))
}

pub fn library_grid(state: &AppState, index: usize) -> bool {
    state
        .column_options_type(index)
        .is_some_and(|kind| grid_for_type(state, kind))
}

pub fn artwork_size(state: &AppState, index: usize) -> u8 {
    state
        .column_options_type(index)
        .filter(|kind| kind.is_album())
        .and_then(|kind| {
            state
                .column_artwork_sizes
                .get(kind.preference_key())
                .copied()
        })
        .unwrap_or_default()
        .min(MAX_GRID_ARTWORK_SIZE)
}

pub fn artwork_size_action(state: &AppState, index: usize, size: u8) -> Option<super::Action> {
    let kind = state
        .column_options_type(index)
        .filter(|kind| kind.is_album())?;
    Some(super::action::SettingsAction::SetColumnArtworkSize { kind, size }.into())
}

/// Ordered adjustments for frontends that present size as menu commands.
pub fn artwork_size_choices(state: &AppState, index: usize) -> Vec<(&'static str, Option<Action>)> {
    if !artwork_size_available(state, index) {
        return Vec::new();
    }
    let size = artwork_size(state, index);
    [
        ("Decrease Artwork Size", size.checked_sub(1)),
        (
            "Increase Artwork Size",
            (size < MAX_GRID_ARTWORK_SIZE).then_some(size + 1),
        ),
    ]
    .into_iter()
    .map(|(label, target)| {
        (
            label,
            target.and_then(|target| artwork_size_action(state, index, target)),
        )
    })
    .collect()
}

pub fn grid_item(item: &BrowseItem) -> bool {
    matches!(item, BrowseItem::Album { .. } | BrowseItem::Artist { .. })
}

pub fn set_layout(state: &AppState, index: usize, grid: bool) -> super::Action {
    use super::action::SettingsAction;
    if state.column_options_type(index) == Some(SortColumnType::Artist) {
        SettingsAction::SetArtistGrid(grid).into()
    } else if let Some(kind @ (SortColumnType::RecentAlbums | SortColumnType::PlayedAlbums)) =
        state.column_options_type(index)
    {
        SettingsAction::SetColumnGrid { kind, grid }.into()
    } else {
        SettingsAction::SetAlbumGrid(grid).into()
    }
}

pub fn artwork_size_available(state: &AppState, index: usize) -> bool {
    state
        .column_options_type(index)
        .is_some_and(SortColumnType::is_album)
        && state
            .browse_nav()
            .and_then(|nav| nav.columns.get(index))
            .is_some_and(|column| column.artwork_visible)
}

/// Set the displayed tracks from the complete artist-scoped release or collection.
pub fn set_compilation_tracks(
    column: &mut BrowseColumn,
    tracks: Vec<crate::library::models::Track>,
) {
    column.compilation_tracks = Some(tracks.into());
    refresh_compilation_tracks(column);
}

fn refresh_compilation_tracks(column: &mut BrowseColumn) {
    let Some((artist, tracks)) = column
        .compilation_artist
        .as_ref()
        .zip(column.compilation_tracks.as_ref())
    else {
        return;
    };
    let artist = crate::services::artist_alias_service::normalize_artist_name(artist);
    let tracks = tracks
        .iter()
        .filter(|track| {
            column.show_all_artists
                || column.artist_track_keys.as_ref().map_or_else(
                    || {
                        crate::services::compilations::recording_credits(track).any(|credit| {
                            crate::services::compilations::credited_to_album_artist(credit, &artist)
                        })
                    },
                    |keys| keys.contains(&track.rating_key),
                )
        })
        .cloned()
        .collect::<Vec<_>>();
    column.replace_content(BrowseItem::from_tracks(&tracks), tracks);
}

pub(crate) fn reset_open_columns(state: &mut AppState) {
    if let Some(folders) = &mut state.folder_state {
        for column in &mut folders.columns {
            if column.is_shuffled() {
                column.unshuffle();
            }
        }
    }
    for nav in [
        &mut state.artist_nav,
        &mut state.playlist_nav,
        &mut state.tag_nav,
    ] {
        for column in &mut nav.columns {
            if column.grouped_by_album()
                || column.sort_mode != ColumnSortMode::Default
                || !column.sort_ascending
            {
                column.end_playlist_editing();
                column.selected_set.clear();
                column.selection_anchor = None;
            }
            if column.grouped_by_album() {
                column.ungroup_by_album();
            }
            let default_sort = if column.last_played_order.is_some() {
                ColumnSortMode::ByLastPlayed
            } else if column.date_added_order.is_some() {
                ColumnSortMode::ByDateAdded
            } else {
                ColumnSortMode::Default
            };
            if column.sort_mode != default_sort
                || column.sort_ascending == default_sort.newest_first()
            {
                column.unshuffle();
                if default_sort.newest_first() {
                    column.apply_sort(default_sort);
                }
            }
            if column.show_all_artists {
                column.show_all_artists = false;
                refresh_compilation_tracks(column);
            }
        }
    }
}

pub fn toggle_all_artists(state: &mut AppState, index: usize) -> Vec<super::Action> {
    let Some(nav) = state.browse_nav_mut() else {
        return vec![];
    };
    let Some(column) = nav.columns.get_mut(index) else {
        return vec![];
    };
    let Some(artist) = column.compilation_artist.clone() else {
        return vec![];
    };
    column.show_all_artists = !column.show_all_artists;
    let show = column.show_all_artists;
    refresh_compilation_tracks(column);
    if let Some(child) = nav.columns.get_mut(index + 1)
        && child.compilation_artist.as_deref() == Some(&artist)
    {
        child.show_all_artists = show;
        refresh_compilation_tracks(child);
    }
    let filter_index = state.list_filter.column;
    if filter_index == index || filter_index == index + 1 {
        super::filtering::refresh_column(state, filter_index)
            .into_iter()
            .collect()
    } else {
        vec![]
    }
}

/// Album caption shared by library presentations, omitting an unknown year.
pub fn album_caption(title: &str, year: Option<u16>) -> std::borrow::Cow<'_, str> {
    match year {
        Some(year) => format!("{title} ({year})").into(),
        None => title.into(),
    }
}

/// Split at the word boundary nearest the typographic midpoint. Renderers keep
/// a single line whenever it fits and use normal wrapping for longer captions.
pub fn caption_lines(caption: &str) -> Option<(&str, &str)> {
    use unicode_width::UnicodeWidthStr;
    let width = caption.width();
    let mut left = 0;
    let mut best = None;
    for (index, ch) in caption.char_indices() {
        if ch.is_whitespace() && left > 0 {
            let right = width.saturating_sub(left + 1);
            if right != 0 && best.is_none_or(|(_, score)| left.abs_diff(right) < score) {
                best = Some((index, left.abs_diff(right)));
            }
        }
        left += unicode_width::UnicodeWidthChar::width(ch).unwrap_or(0);
    }
    best.map(|(i, _)| (caption[..i].trim_end(), caption[i..].trim_start()))
}

pub fn wrapped_caption(caption: &str, width: usize) -> std::borrow::Cow<'_, str> {
    use unicode_width::UnicodeWidthStr;
    if caption.width() > width
        && let Some((a, b)) = caption_lines(caption)
        && a.width().max(b.width()) <= width
    {
        return format!("{a}\n{b}").into();
    }
    caption.into()
}

pub const MAX_GRID_ARTWORK_SIZE: u8 = 8;

pub const GRID_COVER_POINTS: f32 = 72.;

pub fn cover_points(grid: bool, size: u8) -> f32 {
    let base = if grid { GRID_COVER_POINTS } else { 48. };
    base + 16. * f32::from(size.min(MAX_GRID_ARTWORK_SIZE))
}

pub fn artwork_grid_columns(width_points: f32, size: u8) -> usize {
    let minimum = if size == 0 { 2 } else { 1 };
    ((width_points / (64. + cover_points(true, size))) as usize).max(minimum)
}

pub fn terminal_grid_columns(width: u16) -> usize {
    // The recommendation grid uses fixed portrait tiles.
    usize::from((width / 24).clamp(if width >= 12 { 2 } else { 1 }, 8))
}
