//! Queue dispatch handlers: PlayTrack, PlayAlbum, EnqueueAlbum,
//! ClearQueue, RemoveFromQueue, JumpToQueueIndex,
//! EnqueueSelection, PromptSavePlaylist, SaveQueueAsPlaylist.

use crate::app::action::{DataAction, QueueAction, QueueLoadIntent};
use crate::app::state::{
    BrowseCategory, BrowseItem, PlayStatus, PlaybackMode, QueueShuffle, SimilarMode, View,
};
use crate::app::{Action, AppState, Event};
use crate::audio::AudioPlayer;
use crate::library::models::Track;

use anyhow::Result;
use tokio::sync::mpsc;

use super::helpers;

/// Resolve the entire visible folder selection before changing the queue.
fn folder_selection(state: &AppState) -> Option<Vec<Track>> {
    let Some(col) = state.folder_state.as_ref().and_then(|fs| fs.focused()) else {
        return Some(vec![]);
    };
    let rows = col
        .items
        .iter()
        .skip(col.selected_index)
        .filter(|item| item.is_track());
    if let Some(id) = state.sources.active.folder() {
        return Some(rows.map(|item| Track::from_folder(id, &item.key)).collect());
    }
    let catalog = &state.library;
    let fallback = std::cell::OnceCell::new();
    rows.map(|item| {
        let key = item.rating_key.as_ref()?;
        catalog
            .track_lookup
            .by_key
            .get(key)
            .and_then(|&i| catalog.all_tracks.get(i))
            .filter(|track| track.rating_key == *key)
            .or_else(|| {
                fallback
                    .get_or_init(|| {
                        catalog
                            .all_tracks
                            .iter()
                            .map(|t| (t.rating_key.as_str(), t))
                            .collect::<std::collections::HashMap<_, _>>()
                    })
                    .get(key.as_str())
                    .copied()
            })
            .cloned()
    })
    .collect()
}

/// Dispatch queue actions. Returns follow-up actions.
pub fn dispatch(
    event_tx: &mpsc::Sender<Event>,
    action: QueueAction,
    state: &mut AppState,

    audio: &mut AudioPlayer,
) -> Result<Vec<Action>> {
    let mut follow_ups = vec![];

    let enemies = matches!(&action, QueueAction::RemixEnemiesReady(_));
    let replacement_name = if matches!(&action, QueueAction::RemixOppositeDayReady(_)) {
        "Opposite Day"
    } else {
        "Doppelganger"
    };
    match action {
        QueueAction::ReorderSelection { from, to } => {
            crate::app::queue_edit::reorder(state, from, to);
        }
        QueueAction::SetRepeat(mode) => {
            state.queue.repeat = mode;
        }
        QueueAction::PlayTrack(track) => {
            helpers::play_track(event_tx, *track, state, audio);
        }
        QueueAction::PlayTracksNow(tracks) => {
            // Play tracks immediately, replacing queue
            if !tracks.is_empty() {
                helpers::queue_and_play(event_tx, state, audio, tracks, 0);
            }
        }
        QueueAction::UseTrackSelection {
            selection,
            placement,
        } => {
            use crate::app::playback_controls::QueuePlacement;
            let tracks = selection.materialize();
            let action = match placement {
                QueuePlacement::Now => QueueAction::PlayTracksNow(tracks),
                QueuePlacement::Next => QueueAction::EnqueueTracksNext(tracks),
                QueuePlacement::End => QueueAction::TracksLoaded {
                    intent: QueueLoadIntent::Append {
                        label: selection.append_label().into(),
                    },
                    result: Ok(tracks),
                },
            };
            return dispatch(event_tx, action, state, audio);
        }
        QueueAction::EnqueueTrack(track) => {
            state.docked_queue = crate::app::state::DockedQueue::Next;
            crate::app::queue_edit::record(state, "Add track to queue");
            let title = track.title.clone();
            state.playback_buffer_mut().0.push(*track);
            state.set_status(format!("Added \"{}\" to queue", title));
        }

        QueueAction::EnqueueSearchResult | QueueAction::EnqueueSearchResultNext => {
            follow_ups.extend(enqueue_search_result(
                state,
                matches!(action, QueueAction::EnqueueSearchResultNext),
            ));
            state.popups.set_search_active(false);
        }

        QueueAction::EnqueueTracksNext(tracks) => {
            // Ctrl+Shift+E: Insert tracks NEXT in queue (after current track)
            if !tracks.is_empty() {
                let title = tracks.first().map(|t| t.title.clone()).unwrap_or_default();
                let added = helpers::insert_tracks_next(state, tracks);
                if added == 1 {
                    state.set_status(format!(
                        "Inserted \"{}\" next ({} total)",
                        title,
                        state.playback_tracks().len()
                    ));
                } else {
                    state.set_status(format!(
                        "Inserted {} tracks next, starting with \"{}\" ({} total)",
                        added,
                        title,
                        state.playback_tracks().len()
                    ));
                }
            }
        }
        QueueAction::TracksLoaded { intent, result } => {
            if let QueueLoadIntent::ReplaceAndPlay { request_id, .. } = &intent
                && *request_id != state.queue_play_request_id
            {
                tracing::debug!("Ignoring stale queue play load");
                return Ok(follow_ups);
            }
            let tracks = match result {
                Ok(tracks) => tracks,
                Err(error) => {
                    state.set_error(error.message);
                    return Ok(follow_ups);
                }
            };
            if tracks.is_empty() {
                state.set_error("No tracks were returned".to_string());
                return Ok(follow_ups);
            }

            match intent {
                QueueLoadIntent::ReplaceAndPlay {
                    label, shuffled, ..
                } => {
                    let mut tracks = tracks;
                    if shuffled {
                        rand::seq::SliceRandom::shuffle(tracks.as_mut_slice(), &mut rand::rng());
                    }
                    let count = tracks.len();
                    helpers::queue_and_play(event_tx, state, audio, tracks, 0);
                    if let Some(label) = label {
                        state.set_status(format!("Playing {count} tracks {label}"));
                    }
                }
                QueueLoadIntent::Append { label } => {
                    state.docked_queue = crate::app::state::DockedQueue::Next;
                    crate::app::queue_edit::record(state, "Add tracks to queue");
                    let added = tracks.len();
                    state.playback_buffer_mut().0.extend(tracks);
                    state.queue.shuffle = crate::app::state::QueueShuffle::Original;
                    state.set_status(format!("Added {added} tracks {label} to queue"));
                }
                QueueLoadIntent::InsertNext { label } => {
                    let added = helpers::insert_tracks_next(state, tracks);
                    state.set_status(format!(
                        "Inserted {added} tracks {label} next ({} total)",
                        state.playback_tracks().len()
                    ));
                }
            }
        }
        QueueAction::SelectHistory(id) => {
            if let Some(index) = state.listening_history.iter().position(|p| p.id == id) {
                state.history_cursor = index;
            }
        }
        QueueAction::HistoryTrack(id, command) => {
            if let Some(play) = state.listening_history.iter().find(|p| p.id == id) {
                if let Some(track) = play.resolve(state) {
                    follow_ups.extend(crate::app::command_palette::run(
                        crate::app::state::PaletteCommandKind::FromTrackContext {
                            kind: command,
                            track: Box::new(track),
                        },
                        state,
                    ));
                } else {
                    state.set_status("Track unavailable in the current library".into());
                }
            }
        }
        QueueAction::ShowHistory(show) => {
            state.scroll.history_offset = None;
            state.scroll.history_click = None;
            state.docked_queue = if show {
                crate::app::state::DockedQueue::History
            } else {
                crate::app::state::DockedQueue::Next
            };
            state.history_cursor = 0;
        }
        QueueAction::ClearHistory => {
            state
                .history_writer
                .enqueue(crate::app::listening_history::Operation::Clear, event_tx)?;
            state.history_cursor = 0;
        }
        QueueAction::ClearQueue => {
            // Preserve the complete session before clearing; undo restores the queue
            // without unexpectedly restarting stopped playback.
            if !state.playback_tracks().is_empty() {
                state.queue.undo_snapshot = Some(crate::app::state::QueueSnapshot {
                    recorded_at: std::time::Instant::now(),
                    contents: if state.playback_mode == PlaybackMode::Radio {
                        crate::app::state::QueueContents::Radio(Box::new(state.radio.clone()))
                    } else {
                        crate::app::state::QueueContents::Queue {
                            tracks: state.queue.tracks.clone(),
                            index: state.queue.index,
                        }
                    },
                    description: "Clear Queue".into(),
                });
            }
            state.set_playback_mode(PlaybackMode::None);
            state.radio.clear();
            state.queue.tracks.clear();
            state.queue.index = None;
            state.queue.shuffle = crate::app::state::QueueShuffle::Original;
            state.queue_play_request_id = state.queue_play_request_id.wrapping_add(1);
            state.sources.media = crate::app::sources::MediaPreparation::Idle;
            state.playback.preparation_id = state.playback.preparation_id.wrapping_add(1);
            state.list_state.queue_index = 0;
            audio.stop();
            state.playback.request_id = audio.playback_id();
            state.playback.status = PlayStatus::Stopped;
            helpers::reset_current_track(state);
        }
        QueueAction::ToggleQueueShuffle => {
            let shuffle = std::mem::take(&mut state.queue.shuffle);
            if let QueueShuffle::Queue(order) = shuffle {
                restore_shuffle(state, order);
            } else {
                apply_shuffle(state, QueueShuffle::Queue);
            }
        }
        QueueAction::RemoveFromQueue(idx) => {
            follow_ups.extend(remove_tracks(
                event_tx,
                state,
                audio,
                &std::collections::BTreeSet::from([idx]),
            ));
        }
        QueueAction::RemoveQueueSide { row, above } => {
            let len = state.playback_tracks().len();
            if row < len {
                let range = if above { 0..row } else { row + 1..len };
                follow_ups.extend(remove_tracks(event_tx, state, audio, &range.collect()));
            }
        }
        QueueAction::JumpToQueueIndex(idx) => {
            if idx < state.queue.tracks.len() {
                state.set_playback_mode(PlaybackMode::Queue);
                let idx = crate::app::queue_edit::before_jump(state, idx);
                state.queue.index = Some(idx);
                state.list_state.queue_index = idx;
                helpers::play_current_track(event_tx, state, audio);
            }
        }
        QueueAction::EnqueueSelection | QueueAction::EnqueueSelectionNext => {
            let next = matches!(action, QueueAction::EnqueueSelectionNext);
            if state.view == View::Browse && state.browse_category == BrowseCategory::Folders {
                match folder_selection(state) {
                    Some(tracks) if !tracks.is_empty() => {
                        let label = "from folder".into();
                        let intent = if next {
                            QueueLoadIntent::InsertNext { label }
                        } else {
                            QueueLoadIntent::Append { label }
                        };
                        follow_ups.push(
                            QueueAction::TracksLoaded {
                                intent,
                                result: Ok(tracks),
                            }
                            .into(),
                        );
                    }
                    Some(_) => {}
                    None => state.set_error(
                        "Folder tracks are no longer in the catalog; choose Refresh Library".into(),
                    ),
                }
            } else if let Some((key, title)) = selected_album(state) {
                follow_ups.push(queue_album(key, title, next).into());
            } else {
                let tracks = match state.view {
                    View::Browse => state
                        .browse_nav()
                        .and_then(|nav| nav.focused())
                        .filter(|col| matches!(col.selected_item(), Some(BrowseItem::Track { .. })))
                        .map(|col| col.ready_tracks_from(col.selected_index))
                        .unwrap_or_default(),
                    View::Similar if state.similar.mode == SimilarMode::Tracks => state
                        .similar
                        .tracks
                        .get(state.list_state.similar_index..)
                        .unwrap_or_default()
                        .to_vec(),
                    View::Search => search_track_tail(state),
                    _ => vec![],
                };
                follow_ups.extend(queue_tracks(state, tracks, next));
            }
        }
        QueueAction::PromptImportPlaylist => {
            if state.sources.active.navidrome().is_none() || state.downloads.is_offline() {
                state.set_error("Connect to a writable playlist library to import".into());
                return Ok(vec![]);
            }
            state.popups.close_all();
            state
                .popups
                .set_input_dialog(Some(crate::app::state::InputDialog {
                    title: "Import Playlist".into(),
                    input: Default::default(),
                    action_type: crate::app::state::InputDialogAction::ImportPlaylist {
                        generation: state.library_generation,
                    },
                }));
        }
        QueueAction::ImportPlaylist { generation, path } => {
            if generation != state.library_generation || state.downloads.is_offline() {
                return Ok(vec![]);
            }
            if state.sources.active.navidrome().is_none() {
                return Ok(vec![]);
            }
            if !matches!(
                state.library.catalog_loading,
                crate::app::catalog_loading::State::Ready
            ) {
                state.set_error("The full track catalog is required to import a playlist".into());
                return Ok(vec![]);
            }
            let catalog = state.library.all_tracks.clone();
            crate::app::sources::navidrome::effects::spawn(
                state,
                event_tx,
                "playlist-import",
                async move {
                    let (name, keys) = crate::app::tasks::spawn_blocking(move || {
                        crate::services::playlist_export::read_playlist(&path, &catalog)
                    })
                    .await??;
                    let addition = crate::app::sources::navidrome::playlist_edit::Addition::Tracks(
                        keys.into(),
                    );
                    Ok(vec![
                        crate::app::sources::navidrome::NavAction::Command(
                            crate::app::sources::navidrome::commands::Command::CreatePlaylist {
                                generation,
                                name,
                                addition: Some(addition),
                            },
                        )
                        .into(),
                    ])
                },
            );
        }
        QueueAction::PromptExportPlaylist { format, queue } => {
            let (title, tracks) = if queue {
                ("Queue".to_owned(), state.playback_tracks())
            } else if let Some(column) = state.playlist_nav.columns.get(1).filter(|column| {
                !state.playlist_nav.loading
                    && state.playlist_nav.columns.first().and_then(|root| root.selected_item()).is_some_and(|selected| matches!(&column.play_all_row, Some(crate::app::state::PlayAllRow::Playlist { rating_key, .. }) if rating_key == selected.key()))
            }) {
                (
                    state
                        .playlist_nav
                        .columns
                        .first()
                        .and_then(|root| root.selected_item())
                        .map(|item| item.title().to_owned())
                        .unwrap_or_else(|| column.title.clone()),
                    column.tracks.as_slice(),
                )
            } else {
                state.set_error("Open a complete playlist before exporting".into());
                return Ok(vec![]);
            };
            if tracks.is_empty() {
                state.set_error("No tracks to export".into());
                return Ok(vec![]);
            }
            let contents = match crate::services::playlist_export::encode(tracks, format) {
                Ok(text) => std::sync::Arc::new(text.into_bytes()),
                Err(error) => {
                    state.set_error(error.to_string());
                    return Ok(vec![]);
                }
            };
            let name: String = title
                .chars()
                .map(|c| {
                    if c.is_alphanumeric() || " -_".contains(c) {
                        c
                    } else {
                        '_'
                    }
                })
                .collect();
            let directory = dirs::download_dir()
                .or_else(dirs::home_dir)
                .unwrap_or_else(|| std::path::PathBuf::from("."));
            let path = directory.join(format!("{}.{}", name.trim(), format.extension()));
            state.popups.close_all();
            state
                .popups
                .set_input_dialog(Some(crate::app::state::InputDialog {
                    title: "Export Playlist".into(),
                    input: path.to_string_lossy().as_ref().into(),
                    action_type: crate::app::state::InputDialogAction::ExportPlaylist {
                        generation: state.library_generation,
                        contents,
                        format,
                    },
                }));
        }
        QueueAction::ExportPlaylist {
            generation,
            contents,
            path,
        } => {
            if generation != state.library_generation {
                return Ok(vec![]);
            }
            anyhow::ensure!(!path.as_os_str().is_empty(), "Choose an export path");
            let tx = event_tx.clone();
            let target = path.clone();
            crate::app::tasks::spawn(async move {
                let result = crate::app::tasks::spawn_blocking(move || {
                    crate::services::playlist_export::write(&target, &contents)
                })
                .await
                .map_err(|error| crate::app::action::AsyncError {
                    message: error.to_string(),
                })
                .and_then(|result| {
                    result.map_err(|error| crate::app::action::AsyncError {
                        message: error.to_string(),
                    })
                });
                let _ = tx
                    .send(Event::Effect(
                        QueueAction::PlaylistExported {
                            generation,
                            path,
                            result,
                        }
                        .into(),
                    ))
                    .await;
            });
        }
        QueueAction::PlaylistExported {
            generation,
            path,
            result,
        } => {
            if generation != state.library_generation {
                return Ok(vec![]);
            }
            match result {
                Ok(()) => state.set_status(format!("Exported {}", path.display())),
                Err(error) => state.set_error(error.message),
            }
        }
        QueueAction::PromptSavePlaylist => {
            // Show input dialog for playlist name
            let has_tracks = !state.playback_tracks().is_empty();
            if !has_tracks {
                state.set_error("No tracks to save".to_string());
            } else {
                let title = if state.playback_mode == PlaybackMode::Radio {
                    "Save Station as Playlist"
                } else {
                    "Save Queue as Playlist"
                };
                state.popups.close_all();
                state
                    .popups
                    .set_input_dialog(Some(crate::app::state::InputDialog {
                        title: title.to_string(),
                        input: Default::default(),
                        action_type: crate::app::state::InputDialogAction::SavePlaylist,
                    }));
            }
        }

        QueueAction::QueuePlaylistSaved {
            name,
            track_count,
            result,
        } => match result {
            Ok(playlist) => {
                let mut playlists = state.library.playlists.as_ref().clone();
                playlists.retain(|existing| existing.rating_key != playlist.rating_key);
                playlists.push(playlist);
                state.replace_playlists(playlists);
                state
                    .desktop_collapsed_sections
                    .retain(|section| section != "Playlists");
                state.set_status(format!("Saved \"{name}\" ({track_count} tracks)"));
                return Ok(vec![DataAction::LoadPlaylists.into()]);
            }
            Err(error) => {
                state.set_error(error.message);
            }
        },

        QueueAction::RemixShuffle => {
            crate::app::queue_edit::record(state, "Remix: Shuffle");
            apply_shuffle(state, QueueShuffle::Remix);
            state.set_status("Queue shuffled".to_string());
        }
        QueueAction::RemixUndoShuffle => {
            if matches!(state.queue.shuffle, QueueShuffle::Remix(_))
                && let QueueShuffle::Remix(order) = std::mem::take(&mut state.queue.shuffle)
            {
                restore_shuffle(state, order);
                state.set_status("Shuffle undone".to_string());
            } else {
                state.set_error("No shuffle to undo".to_string());
            }
        }
        QueueAction::UndoLastRemix => {
            if let Some(snapshot) = state.queue.undo_snapshot.take() {
                let playing = state
                    .current_track()
                    .map(|track| (track.rating_key.clone(), track.origin.clone()));
                let was_playing = matches!(
                    state.playback.status,
                    PlayStatus::Playing | PlayStatus::Buffering
                );
                let was_paused = state.playback.status == PlayStatus::Paused;
                state.sources.nav_tasks.remove("remix");
                state.queue_play_request_id = state.queue_play_request_id.wrapping_add(1);
                match snapshot.contents {
                    crate::app::state::QueueContents::Radio(radio_snap) => {
                        if state.playback_mode == PlaybackMode::Radio {
                            state.invalidate_radio_refill();
                        } else {
                            state.queue.tracks.clear();
                            state.queue.index = None;
                            state.set_playback_mode(PlaybackMode::Radio);
                        }
                        state.radio = *radio_snap;
                        state.radio.refill = crate::app::state::RadioRefill::Idle;
                        state.queue.shuffle = crate::app::state::QueueShuffle::Original;
                        state.set_status(format!("Undid {} — resumed radio", snapshot.description));
                    }
                    crate::app::state::QueueContents::Queue { tracks, index } => {
                        // Normal queue undo
                        state.queue.tracks = tracks;
                        state.queue.index = index;
                        state.queue.shuffle = crate::app::state::QueueShuffle::Original;
                        state.set_playback_mode(PlaybackMode::Queue);
                        state.set_status(format!("Undid {}", snapshot.description));
                    }
                }
                state.queue.shuffle = crate::app::state::QueueShuffle::Original;
                state.queue.selected.clear();
                state.queue.selection_anchor = None;
                let restored_index = if state.playback_mode == PlaybackMode::Radio {
                    state.radio.track_index
                } else {
                    state.queue.index
                };
                state.list_state.queue_index = restored_index.unwrap_or(0);
                let retained = playing.as_ref().and_then(|(key, origin)| {
                    let matches =
                        |track: &Track| track.rating_key == *key && track.origin == *origin;
                    let tracks = state.playback_tracks();
                    restored_index
                        .filter(|&index| tracks.get(index).is_some_and(matches))
                        .or_else(|| tracks.iter().position(matches))
                });
                if let Some(index) = retained.filter(|_| was_playing || was_paused) {
                    if state.playback_mode == PlaybackMode::Radio {
                        state.radio.track_index = Some(index);
                    } else {
                        state.queue.index = Some(index);
                    }
                    state.list_state.queue_index = index;
                } else if retained.is_none() || retained != restored_index {
                    audio.stop();
                    state.playback.request_id = audio.playback_id();
                    state.playback.preparation_id = state.playback.preparation_id.wrapping_add(1);
                    state.sources.media = crate::app::sources::MediaPreparation::Idle;
                    state.playback.status = PlayStatus::Stopped;
                    helpers::reset_current_track(state);
                    if was_playing {
                        helpers::play_current_track(event_tx, state, audio);
                    }
                }
                if state.current_track().is_some() {
                    follow_ups.push(crate::app::action::SystemAction::LoadArtwork.into());
                }
            } else {
                state.set_error("Nothing to undo".to_string());
            }
        }
        QueueAction::MoveQueueTrackUp
        | QueueAction::MoveQueueTrackDown
        | QueueAction::MoveSelectedTracksUp
        | QueueAction::MoveSelectedTracksDown => {
            let multiple = matches!(
                action,
                QueueAction::MoveSelectedTracksUp | QueueAction::MoveSelectedTracksDown
            );
            let down = matches!(
                action,
                QueueAction::MoveQueueTrackDown | QueueAction::MoveSelectedTracksDown
            );
            let delta = if down { 1 } else { -1 };
            let mut selected: Vec<_> = if multiple {
                state.queue.selected.iter().copied().collect()
            } else {
                vec![state.list_state.queue_index]
            };
            let len = state.playback_tracks().len();
            // A block touching the boundary cannot move; preserve its order.
            if selected.is_empty()
                || selected.iter().any(|&index| {
                    index >= len
                        || index
                            .checked_add_signed(delta)
                            .is_none_or(|next| next >= len)
                })
            {
                return Ok(vec![]);
            }
            if down {
                selected.reverse();
            }
            crate::app::queue_edit::record(state, "Move tracks");
            let (buffer, playing) = state.playback_buffer_mut();
            for &from in &selected {
                crate::app::state::move_queue_occurrence(
                    buffer,
                    playing,
                    from,
                    from.saturating_add_signed(delta),
                );
            }
            if multiple {
                state.queue.selected = selected
                    .into_iter()
                    .map(|index| index.saturating_add_signed(delta))
                    .collect();
            }
            state.list_state.queue_index = state
                .list_state
                .queue_index
                .saturating_add_signed(delta)
                .min(len.saturating_sub(1));
        }
        QueueAction::RemoveSelectedFromQueue => {
            follow_ups.extend(remove_tracks(
                event_tx,
                state,
                audio,
                &state.queue.selected.clone(),
            ));
        }
        QueueAction::RemixBatchReady(mut outcome) | QueueAction::RemixEnemiesReady(mut outcome) => {
            let inserts = std::mem::take(&mut outcome.items);
            if inserts.is_empty() {
                if outcome.failed > 0 {
                    let detail = outcome
                        .first_error
                        .as_ref()
                        .map(|error| error.message.as_str())
                        .unwrap_or("request failed");
                    state.set_error(format!(
                        "Remix could not make changes; {} of {} lookups failed: {}",
                        outcome.failed, outcome.attempted, detail
                    ));
                } else if enemies {
                    state.set_status("Enemies: no eligible tracks in this library".into());
                } else {
                    state.set_status("Remix: no eligible tracks found in this library after excluding queued albums and disallowed artists".to_string());
                }
                return Ok(follow_ups);
            }

            crate::app::queue_edit::record(
                state,
                if enemies {
                    "Enemies"
                } else {
                    "Insert related tracks"
                },
            );
            let inserts_map: std::collections::HashMap<usize, Vec<Track>> =
                inserts.into_iter().collect();

            // Process inserts in reverse index order so earlier splices don't shift later indices
            let mut positions: Vec<usize> = inserts_map.keys().copied().collect();
            positions.sort_unstable_by(|a, b| b.cmp(a));

            let mut total_inserted = 0usize;
            let mut focused = state.list_state.queue_index;
            let (buffer, playing) = state.playback_buffer_mut();
            for pos in positions {
                if let Some(insert_tracks) = inserts_map.get(&pos) {
                    let insert_at = (pos + 1).min(buffer.len());
                    total_inserted += insert_tracks.len();
                    if let Some(index) = playing.as_mut()
                        && *index >= insert_at
                    {
                        *index += insert_tracks.len();
                    }
                    if focused >= insert_at {
                        focused += insert_tracks.len();
                    }
                    buffer.splice(insert_at..insert_at, insert_tracks.iter().cloned());
                }
            }

            state.list_state.queue_index = focused;
            if outcome.failed > 0 {
                state.set_status(format!(
                    "Remix: {} tracks added; {} of {} lookups failed",
                    total_inserted, outcome.failed, outcome.attempted
                ));
            } else {
                state.set_status(format!("Remix complete: {} tracks added", total_inserted));
            }
        }
        QueueAction::RemixDoppelgangerReady(mut outcome)
        | QueueAction::RemixOppositeDayReady(mut outcome) => {
            let replacements = std::mem::take(&mut outcome.items);
            if replacements.is_empty() {
                if outcome.failed > 0 {
                    let detail = outcome
                        .first_error
                        .as_ref()
                        .map(|error| error.message.as_str())
                        .unwrap_or("request failed");
                    state.set_error(format!(
                        "Remix {replacement_name} could not replace tracks; {} of {} lookups failed: {}",
                        outcome.failed, outcome.attempted, detail
                    ));
                } else {
                    state.set_status(format!("Remix: {replacement_name} — no replacements found"));
                }
                return Ok(follow_ups);
            }

            crate::app::queue_edit::record(state, replacement_name);
            let count = replacements.len();
            let (buffer, playing) = state.playback_buffer_mut();
            let replaced_current = replacements
                .iter()
                .any(|(index, _)| *playing == Some(*index));

            for (idx, track) in replacements {
                if idx < buffer.len() {
                    buffer[idx] = track;
                }
            }

            if outcome.failed > 0 {
                state.set_status(format!(
                    "Remix: {replacement_name} — {} replaced; {} of {} lookups failed",
                    count, outcome.failed, outcome.attempted
                ));
            } else {
                state.set_status(format!(
                    "Remix: {replacement_name} — {} tracks replaced",
                    count
                ));
            }

            // Replacing only later tracks must not interrupt the current song.
            if replaced_current {
                helpers::reset_current_track(state);
                follow_ups.push(crate::app::action::PlaybackAction::Stop.into());
                follow_ups.push(crate::app::action::SystemAction::LoadArtwork.into());
            }
        }
        _ => anyhow::bail!("Unsupported library operation reached shared handler"),
    }
    Ok(follow_ups)
}

fn apply_shuffle(state: &mut AppState, kind: fn(Vec<usize>) -> QueueShuffle) {
    let (buffer, playing) = state.playback_buffer_mut();
    let order = crate::services::shuffle_occurrences(buffer, playing);
    state.list_state.queue_index = 0;
    if order.is_empty() {
        return;
    }
    state.queue.selected = order
        .iter()
        .enumerate()
        .filter_map(|(shuffled, original)| {
            state.queue.selected.contains(original).then_some(shuffled)
        })
        .collect();
    state.queue.selection_anchor = state
        .queue
        .selection_anchor
        .and_then(|anchor| order.iter().position(|index| *index == anchor));
    state.queue.shuffle = kind(order);
}

fn restore_shuffle(state: &mut AppState, order: Vec<usize>) {
    if state.playback_tracks().len() != order.len() {
        return;
    }
    state.queue.selected = state
        .queue
        .selected
        .iter()
        .filter_map(|index| order.get(*index).copied())
        .collect();
    state.queue.selection_anchor = state
        .queue
        .selection_anchor
        .and_then(|index| order.get(index).copied());
    let (buffer, playing) = state.playback_buffer_mut();
    crate::services::restore_occurrences(buffer, playing, order);
    state.list_state.queue_index = playing.unwrap_or(0);
}

fn selected_album(state: &AppState) -> Option<(&str, &str)> {
    let album = match state.view {
        View::Browse => {
            return match state.browse_nav()?.selected_item()? {
                BrowseItem::Album { key, title, .. } => Some((key, title)),
                _ => None,
            };
        }
        View::Similar if state.similar.mode == SimilarMode::Albums => {
            state.similar.albums.get(state.list_state.similar_index)?
        }
        View::Related => {
            let (group, header, index) = helpers::navigation::related_flat_resolve(
                &state.related.groups,
                state.list_state.related_index,
            )?;
            if header {
                return None;
            }
            state.related.groups.get(group)?.albums.get(index)?
        }
        _ => return None,
    };
    Some((&album.rating_key, &album.title))
}

fn queue_album(key: &str, title: &str, next: bool) -> QueueAction {
    let rating_key = key.to_owned();
    let title = title.to_owned();
    if next {
        QueueAction::EnqueueAlbumNext { rating_key, title }
    } else {
        QueueAction::EnqueueAlbum { rating_key, title }
    }
}

fn queue_tracks(state: &mut AppState, tracks: Vec<Track>, next: bool) -> Vec<Action> {
    if tracks.is_empty() {
        return vec![];
    }
    if next {
        return vec![QueueAction::EnqueueTracksNext(tracks).into()];
    }
    state.docked_queue = crate::app::state::DockedQueue::Next;
    crate::app::queue_edit::record(state, "Add tracks to queue");
    let added = tracks.len();
    state.queue.shuffle = crate::app::state::QueueShuffle::Original;
    state.playback_buffer_mut().0.extend(tracks);
    state.set_status(format!(
        "Added {added} to queue ({} total)",
        state.playback_tracks().len()
    ));
    vec![]
}

fn search_track_tail(state: &AppState) -> Vec<Track> {
    use super::dispatch_search::resolve_global_index;
    use crate::app::state::SearchTab;
    let Some(results) = &state.search.results else {
        return vec![];
    };
    let start = state.list_state.search_item_index;
    if !matches!(
        resolve_global_index(results, start),
        Some((SearchTab::Tracks, _))
    ) {
        return vec![];
    }
    (start..results.total_count())
        .filter_map(|row| {
            let (section, index) = resolve_global_index(results, row)?;
            (section == SearchTab::Tracks)
                .then(|| results.tracks.get(index))
                .flatten()
                .cloned()
        })
        .collect()
}

fn enqueue_search_result(state: &mut AppState, next: bool) -> Vec<Action> {
    use crate::app::state::SearchTab;
    let Some(results) = &state.search.results else {
        return vec![];
    };
    let row = state.list_state.search_item_index;
    let Some((section, index)) = super::dispatch_search::resolve_global_index(results, row) else {
        return vec![];
    };
    match section {
        SearchTab::Artists => results.artists.get(index).map(|artist| {
            let artist_key = artist.rating_key.clone();
            let artist_name = artist.title.clone();
            if next {
                QueueAction::EnqueueArtistTracksNext {
                    artist_key,
                    artist_name,
                }
            } else {
                QueueAction::EnqueueArtistTracks {
                    artist_key,
                    artist_name,
                }
            }
        }),
        SearchTab::Albums => results
            .albums
            .get(index)
            .map(|a| queue_album(&a.rating_key, &a.title, next)),
        SearchTab::Tracks => return queue_tracks(state, search_track_tail(state), next),
        _ => None,
    }
    .map(Action::from)
    .into_iter()
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::AppState;

    fn make_track(key: &str, title: &str) -> Track {
        Track {
            rating_key: key.to_string(),
            title: title.to_string(),
            ..Default::default()
        }
    }

    fn sample_queue() -> Vec<Track> {
        vec![
            make_track("t1", "Track 1"),
            make_track("t2", "Track 2"),
            make_track("t3", "Track 3"),
            make_track("t4", "Track 4"),
        ]
    }

    #[test]
    fn folder_selection_resolves_every_row_even_before_catalog_indexing() {
        use crate::library::folder::{FolderColumn, FolderItem, FolderNavigationState};
        let mut state = AppState::new();
        let items = ["t2", "t1"]
            .map(|key| FolderItem::track(key.into(), key.into(), key.into(), None, None, None));
        state.folder_state = Some(FolderNavigationState::with_root(
            "library".into(),
            FolderColumn::new(None, "folder".into(), items.into()),
        ));
        state.library.all_tracks = sample_queue().into();
        assert!(
            folder_selection(&state)
                .unwrap()
                .iter()
                .map(|track| track.rating_key.as_str())
                .eq(["t2", "t1"])
        );
        state.library.all_tracks = vec![make_track("t2", "Two")].into();
        assert!(folder_selection(&state).is_none());
    }

    #[test]
    fn enqueue_follows_displayed_search_order_and_ignores_stale_selection() {
        let mut state = AppState::new();
        state.search.results = Some(crate::library::models::SearchResults {
            artists: vec![Default::default()],
            tracks: sample_queue(),
            global_order: vec![4, 2, 0, 3, 1],
            ..Default::default()
        });
        state.list_state.search_item_index = 1;
        let next = enqueue_search_result(&mut state, true);
        assert!(
            matches!(next.as_slice(), [Action::Queue(QueueAction::EnqueueTracksNext(tracks))]
            if tracks.iter().map(|t| t.rating_key.as_str()).eq(["t2", "t3", "t1"]))
        );
        enqueue_search_result(&mut state, false);
        assert!(
            state
                .queue
                .tracks
                .iter()
                .map(|t| t.rating_key.as_str())
                .eq(["t2", "t3", "t1"])
        );
        state.list_state.search_item_index = usize::MAX;
        assert!(enqueue_search_result(&mut state, false).is_empty());
        assert_eq!(state.queue.tracks.len(), 3);
    }

    #[test]
    fn queue_undo_restores_album_replacement_after_successful_load() {
        let (events, _) = mpsc::channel(8);
        let mut audio = AudioPlayer::new_without_audio();
        for previous in [vec![], sample_queue()] {
            let mut state = AppState::new();
            state.queue.index = (!previous.is_empty()).then_some(2);
            let index = state.queue.index;
            state.queue.tracks = previous.clone();
            state.queue_play_request_id = 7;
            let load = |request_id| QueueAction::TracksLoaded {
                intent: QueueLoadIntent::ReplaceAndPlay {
                    shuffled: false,
                    request_id,
                    label: None,
                },
                result: Ok(vec![make_track("album-track", "Album track")]),
            };
            dispatch(&events, load(7), &mut state, &mut audio).unwrap();
            assert_eq!(state.docked_queue, crate::app::state::DockedQueue::Next);
            assert_eq!(state.queue.tracks[0].rating_key, "album-track");
            dispatch(&events, load(6), &mut state, &mut audio).unwrap();
            dispatch(&events, load(7), &mut state, &mut audio).unwrap();
            state.docked_queue = crate::app::state::DockedQueue::Closed;
            dispatch(&events, QueueAction::UndoLastRemix, &mut state, &mut audio).unwrap();
            assert_eq!(state.docked_queue, crate::app::state::DockedQueue::Closed);
            assert!(
                state
                    .queue
                    .tracks
                    .iter()
                    .map(|track| &track.rating_key)
                    .eq(previous.iter().map(|track| &track.rating_key))
            );
            assert_eq!(state.queue.index, index);
            assert!(state.queue.undo_snapshot.is_none());
        }
    }

    #[test]
    fn docked_queue_reveals_explicit_additions_and_preserves_workspace() {
        use crate::app::state::DockedQueue;
        let (events, _) = mpsc::channel(8);
        let mut audio = AudioPlayer::new_without_audio();
        let mut state = AppState::new();
        let workspace = state.view;
        assert_eq!(state.docked_queue, DockedQueue::Closed);
        for initial in [DockedQueue::Closed, DockedQueue::History] {
            state.docked_queue = initial;
            dispatch(
                &events,
                QueueAction::EnqueueTracksNext(vec![]),
                &mut state,
                &mut audio,
            )
            .unwrap();
            assert_eq!(state.docked_queue, initial);
            dispatch(
                &events,
                QueueAction::EnqueueTrack(Box::new(make_track("id", "Song"))),
                &mut state,
                &mut audio,
            )
            .unwrap();
            assert_eq!(state.docked_queue, DockedQueue::Next);
            assert_eq!(state.view, workspace);
        }
    }

    #[test]
    fn removal_and_drag_preserve_playing_occurrence() {
        let mut state = AppState::new();
        let (tx, _) = mpsc::channel(8);
        let mut audio = AudioPlayer::new_without_audio();
        state.queue.tracks = sample_queue();
        state.queue.index = Some(2);
        dispatch(&tx, QueueAction::RemoveFromQueue(0), &mut state, &mut audio).unwrap();
        assert_eq!(state.queue.index, Some(1));
        assert_eq!(state.current_track().unwrap().rating_key, "t3");
        dispatch(
            &tx,
            QueueAction::ReorderSelection { from: 1, to: 3 },
            &mut state,
            &mut audio,
        )
        .unwrap();
        assert_eq!(state.queue.index, Some(2));
        assert_eq!(state.current_track().unwrap().rating_key, "t3");
        assert_eq!(
            state
                .queue
                .tracks
                .iter()
                .map(|t| t.rating_key.as_str())
                .collect::<Vec<_>>(),
            ["t2", "t4", "t3"]
        );
    }

    #[test]
    fn shuffle_restore_preserves_duplicates_and_does_not_discard_edits() {
        let (tx, _) = mpsc::channel(8);
        let mut audio = AudioPlayer::new_without_audio();
        for remix in [false, true] {
            let mut state = AppState::new();
            state.queue.tracks = vec![
                make_track("a", "A"),
                make_track("b", "B"),
                make_track("a", "A"),
            ];
            state.queue.index = Some(2);
            state.queue.selected.insert(2);
            let shuffle = || {
                if remix {
                    QueueAction::RemixShuffle
                } else {
                    QueueAction::ToggleQueueShuffle
                }
            };
            let restore = || {
                if remix {
                    QueueAction::RemixUndoShuffle
                } else {
                    QueueAction::ToggleQueueShuffle
                }
            };
            dispatch(&tx, shuffle(), &mut state, &mut audio).unwrap();
            dispatch(&tx, restore(), &mut state, &mut audio).unwrap();
            assert_eq!(state.queue.index, Some(2));
            assert_eq!(state.queue.selected, [2].into());
            dispatch(&tx, shuffle(), &mut state, &mut audio).unwrap();
            dispatch(
                &tx,
                QueueAction::EnqueueTrack(Box::new(make_track("c", "C"))),
                &mut state,
                &mut audio,
            )
            .unwrap();
            dispatch(&tx, restore(), &mut state, &mut audio).unwrap();
            assert_eq!(state.queue.tracks.len(), 4);
            assert!(
                state
                    .queue
                    .tracks
                    .iter()
                    .any(|track| track.rating_key == "c")
            );
        }
    }
}

fn remove_tracks(
    tx: &mpsc::Sender<Event>,
    state: &mut AppState,
    audio: &mut AudioPlayer,
    selected: &std::collections::BTreeSet<usize>,
) -> Option<Action> {
    let status = state.playback.status;
    if crate::app::queue_edit::remove(state, selected)
        != crate::app::queue_edit::Removal::RemovedPlayback
    {
        return None;
    }
    audio.stop();
    state.playback.request_id = audio.playback_id();
    state.playback.preparation_id = state.playback.preparation_id.wrapping_add(1);
    state.sources.media = crate::app::sources::MediaPreparation::Idle;
    state.playback.status = PlayStatus::Stopped;
    helpers::reset_current_track(state);
    if state.current_track().is_some() && status != PlayStatus::Stopped {
        helpers::play_current_track(tx, state, audio);
        if status == PlayStatus::Paused && state.playback.status != PlayStatus::Stopped {
            audio.pause();
            state.playback.status = PlayStatus::Paused;
        }
    }
    state
        .current_track()
        .map(|_| crate::app::action::SystemAction::LoadArtwork.into())
}
