//! Miller column dispatch handlers for all *ForMiller and *FromMiller actions.

use crate::app::action::{MillerAction, SystemAction};
use crate::app::state::{BrowseColumn, BrowseItem};
use crate::app::{Action, AppState, Event};
use crate::audio::AudioPlayer;
use crate::library::models::Track;

use anyhow::Result;
use tokio::sync::mpsc;

use super::helpers;

/// Collect tracks from a column for playback (shared by Play*TrackFromMiller handlers).
fn collect_tracks_from_column(
    col: &BrowseColumn,
    track_index: usize,
    single_track: bool,
) -> Vec<Track> {
    if col
        .items
        .get(track_index)
        .is_some_and(|item| item.pending_download().is_some())
    {
        return vec![];
    }
    if single_track {
        col.tracks.get(track_index).cloned().into_iter().collect()
    } else {
        col.ready_tracks_from(track_index)
    }
}

/// Max number of album art entries to load at once to avoid blocking the event loop
/// with synchronous disk I/O in LoadAlbumArt.
const ART_BATCH_LIMIT: usize = 30;

/// Collect album art (key, thumb) pairs from a column that aren't already cached or pending.
/// Limited to `ART_BATCH_LIMIT` items around the column's selected_index to avoid
/// blocking the event loop with thousands of synchronous disk reads.
pub(crate) fn collect_art_to_load(
    col: Option<&BrowseColumn>,
    cache: &std::collections::HashMap<String, Vec<u8>>,
    pending: &std::collections::HashSet<String>,
) -> Vec<(String, String)> {
    let Some(col) = col else { return vec![] };
    let total = col.items.len();
    if total == 0 {
        return vec![];
    }

    // Window around selected_index
    let half = ART_BATCH_LIMIT / 2;
    let center = col.selected_index;
    let start = center.saturating_sub(half);
    let end = (center + ART_BATCH_LIMIT).min(total);

    collect_row_art(col, &col.items[start..end], cache, pending)
}

/// Collect art for the viewport of the focused album column.
/// Called after scroll navigation to lazily load art for newly visible items.
pub fn collect_viewport_art(state: &AppState) -> Vec<(String, String)> {
    let nav = match state.browse_nav() {
        Some(n) => n,
        None => return vec![],
    };

    let Some(col) = nav.focused() else {
        return vec![];
    };
    // Only load art for columns with artwork_visible enabled
    if !col.artwork_visible {
        return vec![];
    }

    let has_art_items = col.items.iter().any(|item| {
        matches!(
            item,
            BrowseItem::Album { .. }
                | BrowseItem::Artist { .. }
                | BrowseItem::AllTracks { .. }
                | BrowseItem::Track { .. }
        )
    });
    if !has_art_items {
        return vec![];
    }

    collect_art_to_load(
        Some(col),
        &state.artwork.grid_cache,
        &state.artwork.grid_pending,
    )
}

/// Collect art for EVERY row of `col`, ignoring the
/// `ART_BATCH_LIMIT` viewport window. Used when the user explicitly
/// enables artwork on a long column (a 5,000-track playlist's
/// album-grouping view should fill in cover art across the whole
/// list, not just rows near the cursor). The result still respects
/// the `cache` / `pending` dedup so already-loaded keys aren't
/// requested again.
pub(crate) fn collect_all_art_to_load(
    col: Option<&BrowseColumn>,
    cache: &std::collections::HashMap<String, Vec<u8>>,
    pending: &std::collections::HashSet<String>,
) -> Vec<(String, String)> {
    let Some(col) = col else { return vec![] };
    collect_row_art(col, &col.items, cache, pending)
}

fn collect_row_art(
    column: &BrowseColumn,
    items: &[BrowseItem],
    cache: &std::collections::HashMap<String, Vec<u8>>,
    pending: &std::collections::HashSet<String>,
) -> Vec<(String, String)> {
    let track_keys: std::collections::HashSet<_> = items
        .iter()
        .filter_map(|item| match item {
            BrowseItem::Track { key, .. } => Some(key.as_str()),
            _ => None,
        })
        .collect();
    let track_art = column.tracks.iter().filter_map(|track| {
        if !track_keys.contains(track.rating_key.as_str()) {
            return None;
        }
        let thumb = track.best_thumb()?;
        Some((track.rating_key.as_str(), thumb))
    });
    items
        .iter()
        .filter_map(|item| match item {
            BrowseItem::Album { key, thumb, .. } | BrowseItem::Artist { key, thumb, .. } => {
                thumb.as_deref().map(|thumb| (key.as_str(), thumb))
            }
            BrowseItem::AllTracks { scope, thumb } => scope.artist_key().zip(thumb.as_deref()),
            _ => None,
        })
        .chain(track_art)
        .filter(|(key, _)| !cache.contains_key(*key) && !pending.contains(*key))
        .map(|(key, thumb)| (key.to_owned(), thumb.to_owned()))
        .collect()
}

fn artist_compilation_tracks(state: &AppState, artist_key: &str) -> Option<Vec<Track>> {
    let albums = state.library.compilations.artist_map.get(artist_key)?;
    let mut seen = std::collections::HashSet::new();
    Some(
        albums
            .iter()
            .flat_map(|key| {
                crate::app::sources::navidrome::effects::cached_album_tracks(state, key)
            })
            .filter(|track| seen.insert(track.rating_key.clone()))
            .collect(),
    )
}

/// Follow a pending album link through the artist's discography, including a guest release.
fn pending_artist_album(state: &mut AppState) -> Option<Action> {
    let key = state.search.pending_album_key.take()?;
    let col = state.artist_nav.columns.last_mut()?;
    for (index, item) in col.items.iter().enumerate() {
        let action = match item {
            BrowseItem::Album {
                key: album_key,
                title,
                ..
            } if album_key == &key => {
                state.library.selected_album_title = title.clone();
                MillerAction::LoadAlbumTracksForMiller {
                    album_key: key,
                    replace_child: false,
                }
            }
            BrowseItem::Appearances { artist_key }
                if state
                    .library
                    .compilations
                    .guest_albums
                    .get(artist_key)
                    .is_some_and(|albums| albums.contains(&key)) =>
            {
                state.search.pending_album_key = Some(key);
                MillerAction::LoadAppearancesForMiller {
                    artist_key: artist_key.clone(),
                    replace_child: false,
                }
            }
            _ => continue,
        };
        col.selected_index = index;
        return Some(action.into());
    }
    None
}

/// Dispatch Miller column actions. Returns follow-up actions.
pub fn dispatch(
    event_tx: &mpsc::Sender<Event>,
    action: MillerAction,
    state: &mut AppState,

    audio: &mut AudioPlayer,
) -> Result<Vec<Action>> {
    match action {
        MillerAction::LoadGenreAlbumsForMiller {
            genre_key,
            replace_child,
        } if state.browse_category == crate::app::state::BrowseCategory::Decades => {
            state.tag_nav_request_id = state.tag_nav_request_id.wrapping_add(1);
            let albums = state
                .library
                .albums
                .iter()
                .filter(|album| crate::services::release_dates::matches_decade(album, &genre_key))
                .cloned()
                .collect();
            return Ok(vec![
                MillerAction::GenreAlbumsForMillerLoaded {
                    request_id: state.tag_nav_request_id,
                    genre_name: format!("{genre_key}s"),
                    replace_child,
                    result: Ok(albums),
                }
                .into(),
            ]);
        }
        MillerAction::OpenAlbumDetails => {
            if let Some(column) = state
                .browse_nav_mut()
                .and_then(|nav| nav.columns.get_mut(nav.focused_column))
                && column.has_album_details()
            {
                state.track_pane_open = false;
                state.miller_reveal_right = true;
                state.artwork.navigation = crate::app::state::ArtworkNavigation::Settled;
                if let Some(cover) = state
                    .browse_nav()
                    .and_then(|n| n.focused())
                    .and_then(|c| crate::app::details::album_cover(state, c))
                    && !state.artwork.grid_cache.contains_key(&cover.0)
                    && !state.artwork.grid_pending.contains(&cover.0)
                {
                    return Ok(vec![SystemAction::LoadAlbumArt(vec![cover]).into()]);
                }
            }
        }

        // ================================================================
        // Miller Column Actions for Artists View
        // ================================================================
        MillerAction::ArtistAlbumsForMillerLoaded {
            request_id,
            artist_key,
            replace_child,
            is_catalog_artist,
            result,
        } => {
            if state.artist_nav_request_id != request_id {
                return Ok(vec![]);
            }
            match result {
                Ok(albums) => {
                    // Start with albums, then merge any from preloaded state.library.albums
                    // that the API missed (e.g. compilation-subtype albums)
                    let mut all_albums = albums;
                    if is_catalog_artist {
                        let api_keys: std::collections::HashSet<&str> =
                            all_albums.iter().map(|a| a.rating_key.as_str()).collect();
                        let missing: Vec<_> = state
                            .library
                            .albums
                            .iter()
                            .filter(|a| {
                                a.parent_rating_key.as_deref() == Some(&*artist_key)
                                    && !api_keys.contains(a.rating_key.as_str())
                            })
                            .cloned()
                            .collect();
                        if !missing.is_empty() {
                            tracing::debug!(
                                "Merging {} albums from preload that API didn't return for artist {}",
                                missing.len(),
                                artist_key
                            );
                            all_albums.extend(missing);
                        }
                    }

                    let items = artist_album_items(
                        state,
                        &artist_key,
                        &state.library.selected_artist_name,
                        &all_albums,
                    );

                    let title = format!("albums \u{2014} {}", state.library.selected_artist_name);
                    let mut col = BrowseColumn::new(title, items);
                    if (state.sources.active.navidrome().is_some() || state.downloads.is_offline())
                        && crate::services::biography::identifies_artist(
                            &state.library.selected_artist_name,
                        )
                    {
                        let name = state.library.selected_artist_name.clone();
                        col.artist_header = Some(helpers::biography::column_info(
                            state, event_tx, artist_key, name,
                        ));
                    }
                    state.initialize_column_artwork(&mut col);
                    state.artist_nav.drill_column(col, replace_child);
                    state.miller_reveal_right = true;

                    let column = state.artist_nav.columns.last();
                    let mut art_batch = collect_art_to_load(
                        column,
                        &state.artwork.grid_cache,
                        &state.artwork.grid_pending,
                    );
                    if let Some(header) = column.and_then(|column| column.artist_header.as_ref())
                        && !state.artwork.grid_cache.contains_key(&header.artist_key)
                        && !state.artwork.grid_pending.contains(&header.artist_key)
                        && let Some(thumb) = header.document.cover_art.as_ref().or_else(|| {
                            state
                                .library
                                .artists
                                .iter()
                                .chain(&state.library.track_artists)
                                .find(|artist| artist.rating_key == header.artist_key)?
                                .thumb
                                .as_ref()
                        })
                    {
                        art_batch.insert(0, (header.artist_key.clone(), thumb.clone()));
                    }

                    let mut actions: Vec<_> = pending_artist_album(state).into_iter().collect();
                    if !art_batch.is_empty() {
                        actions.push(SystemAction::LoadAlbumArt(art_batch).into());
                    }
                    state.artist_nav.loading = false;
                    return Ok(actions);
                }
                Err(error) => {
                    state.set_error(error.message);
                }
            }
            state.artist_nav.loading = false;
        }

        MillerAction::AlbumTracksForMillerLoaded {
            request_id,
            album_key,
            album_title,
            replace_child,
            result,
        } => {
            if state.artist_nav_request_id != request_id {
                return Ok(vec![]);
            }
            match result {
                Ok(tracks) => {
                    state
                        .library
                        .visited_album_tracks
                        .insert(album_key.clone(), tracks.clone());
                    let items = state.track_items(&tracks);
                    let title = format!("tracks \u{2014} {}", album_title);
                    // Store full tracks for playback (includes media info)
                    let mut col = BrowseColumn::new_with_tracks(title, items, tracks);
                    state.initialize_column_artwork(&mut col);
                    col.play_all_row = Some(crate::app::state::PlayAllRow::Album {
                        rating_key: album_key.clone(),
                        title: album_title,
                    });
                    col.header_selection = crate::app::state::ColumnHeaderSelection::Play;
                    state.artist_nav.drill_column(col, replace_child);
                    state.miller_reveal_right = true;
                }
                Err(error) => {
                    state.set_error(error.message);
                }
            }
            state.artist_nav.loading = false;
        }

        MillerAction::ArtistAllTracksForMillerLoaded {
            request_id,
            replace_child,
            result,
        } => {
            if state.artist_nav_request_id != request_id {
                return Ok(vec![]);
            }
            match result {
                Ok(mut tracks) => {
                    let compilation = state.artist_nav.focused().and_then(|parent| {
                        match parent.selected_item()? {
                            BrowseItem::AllTracks {
                                scope:
                                    crate::app::state::AllTracksScope::Artist {
                                        artist_key,
                                        artist_name,
                                    },
                                ..
                            } => Some((
                                artist_name.clone(),
                                artist_compilation_tracks(state, artist_key)?,
                            )),
                            _ => None,
                        }
                    });
                    let items = state.track_items(&tracks);
                    let title = format!("tracks ({})", tracks.len());
                    // Store full tracks for playback (includes media info).
                    let mut col =
                        BrowseColumn::new_with_tracks(title, items, std::mem::take(&mut tracks));
                    if let Some((artist, extra)) = compilation {
                        let baseline: std::collections::HashSet<_> = col
                            .tracks
                            .iter()
                            .map(|track| track.rating_key.clone())
                            .collect();
                        let mut full =
                            std::sync::Arc::unwrap_or_clone(std::mem::take(&mut col.tracks));
                        full.extend(
                            extra
                                .into_iter()
                                .filter(|track| !baseline.contains(&track.rating_key)),
                        );
                        col.compilation_artist = Some(artist);
                        col.artist_track_keys = Some(baseline.into());
                        col.title = "All Tracks".into();
                        crate::app::view_options::set_compilation_tracks(&mut col, full);
                    }
                    col.play_all_row = Some(crate::app::state::PlayAllRow::AllTracks {
                        label: "Play all tracks".to_string(),
                    });
                    col.header_selection = crate::app::state::ColumnHeaderSelection::Play;
                    state.artist_nav.drill_column(col, replace_child);
                    state.miller_reveal_right = true;
                }
                Err(error) => {
                    state.set_error(error.message);
                }
            }
            state.artist_nav.loading = false;
        }

        MillerAction::PlayTrackFromMiller {
            column_index,
            track_index,
            single_track,
        } => {
            if let Some(col) = state.artist_nav.columns.get(column_index) {
                let tracks = collect_tracks_from_column(col, track_index, single_track);
                if !tracks.is_empty() {
                    helpers::queue_and_play(event_tx, state, audio, tracks, 0);
                }
            }
        }
        // Miller Column Actions for Genres View
        // ================================================================
        MillerAction::GenreAlbumsForMillerLoaded {
            request_id,
            genre_name,
            replace_child,
            result,
        } => {
            if state.tag_nav_request_id != request_id {
                return Ok(vec![]);
            }
            match result {
                Ok(albums) => {
                    let items =
                        BrowseItem::from_albums(&albums, &state.library.album_display_artist);
                    let title = if genre_name.is_empty() {
                        "albums".to_string()
                    } else {
                        format!("albums \u{2014} {}", genre_name)
                    };
                    let mut col = BrowseColumn::new(title, items);
                    state.initialize_column_artwork(&mut col);
                    state.tag_nav.drill_column(col, replace_child);
                    state.miller_reveal_right = true;

                    // Preload all album art for the newly pushed column
                    {
                        let art_batch = collect_art_to_load(
                            state.tag_nav.columns.last(),
                            &state.artwork.grid_cache,
                            &state.artwork.grid_pending,
                        );
                        if !art_batch.is_empty() {
                            state.tag_nav.loading = false;
                            return Ok(vec![SystemAction::LoadAlbumArt(art_batch).into()]);
                        }
                    }
                }
                Err(error) => {
                    state.set_error(error.message);
                }
            }
            state.tag_nav.loading = false;
        }

        MillerAction::GenreTracksForMillerLoaded {
            request_id,
            album_key,
            album_name,
            replace_child,
            result,
        } => {
            if state.tag_nav_request_id != request_id {
                return Ok(vec![]);
            }
            match result {
                Ok(tracks) => {
                    let items = state.track_items(&tracks);
                    let title = if album_name.is_empty() {
                        "tracks".to_string()
                    } else {
                        format!("tracks \u{2014} {}", album_name)
                    };
                    // Store full tracks for playback (includes media info)
                    let mut col = BrowseColumn::new_with_tracks(title, items, tracks);
                    state.initialize_column_artwork(&mut col);
                    col.play_all_row = Some(crate::app::state::PlayAllRow::Album {
                        rating_key: album_key.clone(),
                        title: album_name.clone(),
                    });
                    col.header_selection = crate::app::state::ColumnHeaderSelection::Play;
                    state.tag_nav.drill_column(col, replace_child);
                    state.miller_reveal_right = true;
                }
                Err(error) => {
                    state.set_error(error.message);
                }
            }
            state.tag_nav.loading = false;
        }

        MillerAction::PlayGenreTrackFromMiller {
            column_index,
            track_index,
            single_track,
        } => {
            if let Some(col) = state.tag_nav.columns.get(column_index) {
                let tracks = collect_tracks_from_column(col, track_index, single_track);
                if !tracks.is_empty() {
                    helpers::queue_and_play(event_tx, state, audio, tracks, 0);
                }
            }
        }
        // Miller Column Actions for Playlists View
        // ================================================================
        MillerAction::PlayPlaylistTrackFromMiller {
            column_index,
            track_index,
            single_track,
        } => {
            if let Some(col) = state.playlist_nav.columns.get(column_index) {
                let tracks = collect_tracks_from_column(col, track_index, single_track);
                if !tracks.is_empty() {
                    helpers::queue_and_play(event_tx, state, audio, tracks, 0);
                }
            }
        }
        MillerAction::LoadCompilationsForMiller { replace_child } => {
            // List the track collection before individual releases.
            let auto_drill = replace_child;
            let mut items: Vec<BrowseItem> = BrowseItem::from_albums(
                &state.library.compilations.albums,
                &state.library.album_display_artist,
            );
            items.insert(
                0,
                BrowseItem::AllTracks {
                    scope: crate::app::state::AllTracksScope::AllCompilations,
                    thumb: None,
                },
            );
            let mut col = BrowseColumn::new("compilations", items);
            state.initialize_column_artwork(&mut col);
            state.artist_nav.drill_column(col, auto_drill);
            state.miller_reveal_right = true;

            // Batch load album art for visible items
            let art_batch = collect_viewport_art(state);
            if !art_batch.is_empty() {
                return Ok(vec![SystemAction::LoadAlbumArt(art_batch).into()]);
            }
        }

        MillerAction::LoadAppearancesForMiller {
            artist_key,
            replace_child,
        } => {
            let keys = state.library.compilations.guest_albums.get(&artist_key);
            let albums: Vec<_> = state
                .library
                .albums
                .iter()
                .filter(|album| keys.is_some_and(|keys| keys.contains(&album.rating_key)))
                .cloned()
                .collect();
            let mut column = BrowseColumn::new(
                "Appearances",
                BrowseItem::from_albums(&albums, &Default::default()),
            );
            state.initialize_column_artwork(&mut column);
            state.artist_nav.drill_column(column, replace_child);
            state.miller_reveal_right = true;
            let mut actions: Vec<_> = pending_artist_album(state).into_iter().collect();
            let art = collect_viewport_art(state);
            if !art.is_empty() {
                actions.push(SystemAction::LoadAlbumArt(art).into());
            }
            return Ok(actions);
        }

        MillerAction::LoadCompilationAlbumsForMiller {
            artist_key,
            artist_name,
            replace_child,
        } => {
            // Show compilation albums for this artist, with "All Tracks" pinned at top
            let auto_drill = replace_child;
            if let Some(album_keys) = state.library.compilations.artist_map.get(&artist_key) {
                let album_keys_set: std::collections::HashSet<&str> =
                    album_keys.iter().map(|s| s.as_str()).collect();
                let albums: Vec<_> = state
                    .library
                    .compilations
                    .albums
                    .iter()
                    .filter(|a| album_keys_set.contains(a.rating_key.as_str()))
                    .cloned()
                    .collect();

                let artist_thumb = state
                    .library
                    .artists
                    .iter()
                    .find(|a| a.rating_key == artist_key)
                    .or_else(|| {
                        state
                            .library
                            .track_artists
                            .iter()
                            .find(|a| a.rating_key == artist_key)
                    })
                    .and_then(|a| a.thumb.clone());

                let mut items: Vec<BrowseItem> =
                    BrowseItem::from_albums(&albums, &state.library.album_display_artist);
                items.insert(
                    0,
                    BrowseItem::AllTracks {
                        scope: crate::app::state::AllTracksScope::CompilationsByArtist {
                            artist_key: artist_key.clone(),
                            artist_name: artist_name.clone(),
                        },
                        thumb: artist_thumb,
                    },
                );

                let mut col = BrowseColumn::new("Compilations", items);
                col.compilation_artist = Some(artist_name);
                state.initialize_column_artwork(&mut col);
                state.artist_nav.drill_column(col, auto_drill);
                state.miller_reveal_right = true;

                // Preload album art
                let art_batch = {
                    collect_art_to_load(
                        state.artist_nav.columns.last(),
                        &state.artwork.grid_cache,
                        &state.artwork.grid_pending,
                    )
                };
                if !art_batch.is_empty() {
                    return Ok(vec![SystemAction::LoadAlbumArt(art_batch).into()]);
                }
            }
        }

        MillerAction::LoadCompilationAllTracksForMiller {
            artist_key,
            artist_name,
            replace_child,
        } => {
            // Keep the complete track set for the Show All Artists option.
            let auto_drill = replace_child;
            if let Some(tracks) = artist_compilation_tracks(state, &artist_key) {
                let mut col = BrowseColumn::new("All Tracks", vec![]);
                col.compilation_artist = Some(artist_name);
                col.show_all_artists = state
                    .artist_nav
                    .focused()
                    .is_some_and(|parent| parent.show_all_artists);
                crate::app::view_options::set_compilation_tracks(&mut col, tracks);
                col.play_all_row = Some(crate::app::state::PlayAllRow::AllTracks {
                    label: "Play compilation tracks".to_string(),
                });
                col.header_selection = crate::app::state::ColumnHeaderSelection::Play;
                state.artist_nav.drill_column(col, auto_drill);
                state.miller_reveal_right = true;
            }
        }

        MillerAction::LoadAllCompilationTracksForMiller { replace_child } => {
            // Load all tracks from all compilation albums
            let auto_drill = replace_child;
            let album_keys_set: std::collections::HashSet<&str> = state
                .library
                .compilations
                .albums
                .iter()
                .map(|a| a.rating_key.as_str())
                .collect();
            let tracks: Vec<_> = state
                .library
                .all_tracks
                .iter()
                .filter(|t| {
                    t.parent_rating_key
                        .as_deref()
                        .is_some_and(|pk| album_keys_set.contains(pk))
                })
                .cloned()
                .collect();
            let items = state.track_items(&tracks);
            let title = format!("tracks ({})", tracks.len());
            let mut col = BrowseColumn::new_with_tracks(title, items, tracks);
            col.play_all_row = Some(crate::app::state::PlayAllRow::AllTracks {
                label: "Play all compilation tracks".to_string(),
            });
            col.header_selection = crate::app::state::ColumnHeaderSelection::Play;
            state.artist_nav.drill_column(col, auto_drill);
            state.miller_reveal_right = true;
        }

        MillerAction::AlbumTracksRefreshed {
            request_id,
            tag_section,
            column_index,
            result,
        } => {
            let current_request_id = if tag_section {
                state.tag_nav_request_id
            } else {
                state.artist_nav_request_id
            };
            if current_request_id != request_id {
                return Ok(vec![]);
            }
            match result {
                Ok(tracks) => {
                    if let Some(key) = tracks
                        .first()
                        .and_then(|track| track.parent_rating_key.clone())
                    {
                        state
                            .library
                            .visited_album_tracks
                            .insert(key, tracks.clone());
                    }
                    let items = state.track_items(&tracks);

                    // Determine which nav owns the focused track column
                    let nav = if state.browse_category.is_tag_section() {
                        &mut state.tag_nav
                    } else {
                        &mut state.artist_nav
                    };

                    if let Some(col) = nav.columns.get_mut(column_index) {
                        let old_idx = col.selected_index;
                        if col.compilation_tracks.is_some() {
                            crate::app::view_options::set_compilation_tracks(col, tracks);
                        } else {
                            col.alphabet.take();
                            col.items = items;
                            col.tracks = tracks.into();
                        }
                        col.selected_index = old_idx.min(col.items.len().saturating_sub(1));
                    }
                    state.set_status("Album tracks refreshed".to_string());
                }
                Err(error) => {
                    state.set_error(error.message);
                }
            }
        }
        _ => anyhow::bail!("Unsupported library operation reached shared handler"),
    }
    Ok(vec![])
}

pub(crate) fn artist_album_items(
    state: &AppState,
    artist_key: &str,
    artist_name: &str,
    all_albums: &[crate::library::models::Album],
) -> Vec<BrowseItem> {
    let all_tracks = BrowseItem::AllTracks {
        scope: crate::app::state::AllTracksScope::Artist {
            artist_key: artist_key.to_owned(),
            artist_name: artist_name.to_owned(),
        },
        thumb: None,
    };

    let mut items: Vec<BrowseItem> =
        BrowseItem::from_albums(all_albums, &state.library.album_display_artist);

    // Append single-artist compilations (albums where this artist
    // is the sole performer but parent is a different artist)
    if let Some(solo_comps) = state.library.compilations.single_artist.get(artist_key) {
        let existing_keys: std::collections::HashSet<&str> =
            all_albums.iter().map(|a| a.rating_key.as_str()).collect();
        let new_comps: Vec<_> = solo_comps
            .iter()
            .filter(|a| !existing_keys.contains(a.rating_key.as_str()))
            .cloned()
            .collect();
        if !new_comps.is_empty() {
            items.extend(BrowseItem::from_albums(
                &new_comps,
                &state.library.album_display_artist,
            ));
        }
    }

    // Keep the whole-artist track list pinned before albums.
    items.insert(0, all_tracks);
    if state
        .library
        .compilations
        .guest_albums
        .contains_key(artist_key)
    {
        items.insert(
            1,
            BrowseItem::Appearances {
                artist_key: artist_key.to_owned(),
            },
        );
    }
    if state
        .library
        .compilations
        .artist_map
        .contains_key(artist_key)
    {
        items.insert(
            1,
            BrowseItem::CompilationTracks {
                artist_key: artist_key.to_owned(),
                artist_name: artist_name.to_owned(),
            },
        );
    }

    items
}
