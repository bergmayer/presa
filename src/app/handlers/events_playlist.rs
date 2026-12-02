//! Shared playlist column loading and presentation, independent of transport.
use crate::app::action::SystemAction;
use crate::app::event::PlaylistEvent;
use crate::app::{Action, AppState};

pub fn handle(event: PlaylistEvent, state: &mut AppState) -> Vec<Action> {
    let PlaylistEvent {
        library_key,
        request_id,
        playlist_key,
        tracks,
    } = event;
    if state.active_library.as_ref() != Some(&library_key)
        || state.playlist_nav_request_id != request_id
    {
        return vec![];
    }
    let Some(playlist) = state
        .playlist_nav
        .columns
        .first()
        .and_then(|column| column.selected_item())
        .filter(|item| item.key() == playlist_key)
    else {
        return vec![];
    };
    let playlist_name = playlist.title().to_owned();
    state.playlist_nav.loading = false;
    let tracks = match tracks {
        Ok(tracks) => tracks,
        Err(error) => {
            state.set_error(error.message);
            return vec![];
        }
    };

    state.playlist_nav.focused_column = 0;
    let count = tracks.len();
    let unit = if count == 1 { "track" } else { "tracks" };
    let count_str = format!("{count} {unit}");
    let title = if playlist_name.is_empty() {
        count_str
    } else {
        format!("{playlist_name} — {count_str}")
    };
    let items = state.track_items(&tracks);
    let mut col = crate::app::state::BrowseColumn::new_with_tracks(title, items, tracks);
    col.play_all_row = Some(crate::app::state::PlayAllRow::Playlist {
        rating_key: playlist_key.clone(),
        title: playlist_name,
    });
    col.header_selection = crate::app::state::ColumnHeaderSelection::Play;
    // Grouping belongs to the playlist; artwork visibility belongs to the column type.
    let saved_view = state
        .active_library
        .as_ref()
        .and_then(|lib| state.playlist_views.get(lib))
        .and_then(|m| m.get(&playlist_key))
        .copied()
        .unwrap_or_default();
    state.initialize_column_artwork(&mut col);
    let artwork_visible = col.artwork_visible;
    if saved_view.group_by_album {
        col.group_by_album();
    }
    state.playlist_nav.push_column(col);

    if !artwork_visible {
        return vec![];
    }

    let batch = super::dispatch_miller::collect_all_art_to_load(
        state.playlist_nav.columns.last(),
        &state.artwork.grid_cache,
        &state.artwork.grid_pending,
    );
    if batch.is_empty() {
        vec![]
    } else {
        vec![SystemAction::LoadAlbumArt(batch).into()]
    }
}
