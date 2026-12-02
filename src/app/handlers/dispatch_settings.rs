//! Settings persistence, cache management and shared adventure completion.

use crate::app::action::SettingsAction;
use crate::app::state::{PlaybackMode, QueueSortMode, SettingsSection, View};
use crate::app::{Action, AppState, Event};
use crate::audio::AudioPlayer;
use crate::config::Config;

use anyhow::Result;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use tokio::sync::mpsc;

use super::helpers;

static CONFIG_SAVE_REVISION: AtomicU64 = AtomicU64::new(1);
static LAST_CONFIG_SAVE_REVISION: AtomicU64 = AtomicU64::new(0);
static CONFIG_SAVE_LOCK: Mutex<()> = Mutex::new(());

/// Serialize atomic config-file replacements on a blocking worker. A monotonic
/// revision prevents an older worker that starts late from overwriting a newer
/// in-memory settings snapshot.
pub(crate) fn save_config_in_background(
    event_tx: &mpsc::Sender<Event>,
    config: &Config,
    operation: &'static str,
) {
    let revision = CONFIG_SAVE_REVISION.fetch_add(1, Ordering::Relaxed);
    let snapshot = config.clone();
    let event_tx = event_tx.clone();
    crate::app::tasks::spawn_blocking(move || {
        let _guard = CONFIG_SAVE_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if revision < LAST_CONFIG_SAVE_REVISION.load(Ordering::Acquire) {
            return;
        }
        // Claim the revision before touching disk. If this write fails, an
        // older snapshot must still not be allowed to "recover" by replacing
        // the newer in-memory configuration.
        LAST_CONFIG_SAVE_REVISION.store(revision, Ordering::Release);
        match crate::config::save_config(&snapshot) {
            Ok(()) => {}
            Err(error) => {
                let _ = event_tx.blocking_send(Event::Effect(
                    SettingsAction::PersistenceFailed {
                        operation: operation.to_string(),
                        error: error.to_string(),
                    }
                    .into(),
                ));
            }
        }
    });
}

fn apply_artwork_cache_clear(count: usize, state: &mut AppState) {
    state.artwork.clear_grid_art();
    state.artwork.current_data = None;
    state.artwork.current_thumb = None;
    state.artwork.fetch = crate::app::state::ArtworkFetch::Idle;
    state.set_status(format!("Cleared {} artwork cache files", count));
}

fn reset_view_preferences(state: &mut AppState, config: &mut Config) {
    let defaults = crate::config::UiConfig::default();
    config.ui.album_layout = defaults.album_layout;
    config.ui.artist_grid = defaults.artist_grid;
    config.ui.column_grids.clear();
    config.ui.column_artwork_sizes.clear();
    config.ui.dated_album_sorts.clear();
    config.ui.library_view_settings.clear();
    config.ui.artwork_mode = defaults.artwork_mode;
    config.ui.album_art_size = defaults.album_art_size;
    config.ui.show_album_art = defaults.show_album_art;
    config.ui.ui_scale = defaults.ui_scale;
    config.ui.hidden_sections = defaults.hidden_sections;
    config.ui.desktop_hidden_library_roots.clear();
    config.ui.hidden_collections.clear();
    config.ui.desktop_collapsed_sections.clear();
    state.album_grid = config.ui.album_layout == crate::config::AlbumLayout::Grid;
    state.artist_grid = config.ui.artist_grid;
    state.column_grids.clear();
    state.column_artwork_sizes.clear();
    state.artwork.column_visibility.clear();
    state.artwork.mode = crate::app::state::ArtworkMode::from_config(&config.ui.artwork_mode);
    state.hidden_sections.clone_from(&config.ui.hidden_sections);
    state.desktop_hidden_library_roots.clear();
    state.hidden_collections.clear();
    state.desktop_collapsed_sections.clear();
    state.tui_sidebar_visible = true;
    state.view_reset_generation = state.view_reset_generation.wrapping_add(1);
    state.playlist_views.clear();
    state.downloads.group_by_album = false;
    config.ui.show_compilation_only_artists = false;
    if state.show_compilation_only_artists {
        if state.artist_nav.columns.first().is_some_and(|column| {
            column
                .items
                .first()
                .is_some_and(|item| matches!(item, crate::app::state::BrowseItem::AllArtists))
        }) {
            state.set_compilation_artists_visible(false);
        } else {
            state.show_compilation_only_artists = false;
            state.revealed_compilation_artist = None;
        }
    }
    crate::app::view_options::reset_open_columns(state);
}

/// Dispatch settings/cache/adventure actions. Returns follow-up actions.
pub fn dispatch(
    event_tx: &mpsc::Sender<Event>,
    config: &mut Config,
    action: SettingsAction,
    state: &mut AppState,

    audio: &mut AudioPlayer,
) -> Result<Vec<Action>> {
    let mut follow_ups = vec![];

    match action {
        SettingsAction::RememberPlaylistDestination(key) => {
            if let Some(library) = state.active_library.clone() {
                state
                    .last_playlist_destinations
                    .insert(library.clone(), key.clone());
                if config
                    .ui
                    .last_playlist_destinations
                    .insert(library, key.clone())
                    .as_ref()
                    != Some(&key)
                {
                    follow_ups.push(SettingsAction::SaveSettings.into());
                }
            }
        }
        SettingsAction::PersistCommandHistory => {
            config.ui.command_history = state.palette.history.clone();
            config.ui.desktop_command_history.clear();
            save_config_in_background(event_tx, config, "save command history");
        }
        SettingsAction::SetLibraryRootVisible { root, visible } => {
            crate::app::sidebar::set_library_root_visible(state, root, visible);
            config.ui.desktop_hidden_library_roots = state.desktop_hidden_library_roots.clone();
            config.ui.hidden_sections = state.hidden_sections.clone();
            save_config_in_background(event_tx, config, "save sidebar visibility");
        }

        SettingsAction::ToggleSidebarGroup(title) => {
            if state.desktop_collapsed_sections.contains(&title) {
                state
                    .desktop_collapsed_sections
                    .retain(|item| item != &title);
            } else {
                state.desktop_collapsed_sections.push(title);
            }
            config.ui.desktop_collapsed_sections = state.desktop_collapsed_sections.clone();
            save_config_in_background(event_tx, config, "save sidebar disclosures");
        }

        SettingsAction::PersistenceFailed { operation, error } => {
            state.set_error(format!("Failed to {operation}: {error}"));
        }

        SettingsAction::SetSinglesTrackLimit(limit) => {
            if !(1..=crate::services::singles::MAX_LIMIT).contains(&limit) {
                state.set_error(format!(
                    "Singles track limit must be between 1 and {}",
                    crate::services::singles::MAX_LIMIT
                ));
                return Ok(vec![]);
            }
            state.singles_track_limit = limit;
            config.ui.singles_track_limit = limit;
            if state.desktop_library_root == crate::app::state::LibraryRoot::Singles
                && state.browse_category == crate::app::state::BrowseCategory::Library
            {
                crate::app::album_collections::refresh_singles(state);
            }
            save_config_in_background(event_tx, config, "save singles track limit");
        }
        SettingsAction::RememberSearchResult(result) => {
            if let Some(key) = &state.active_library {
                let recent = config.recent_search_results.entry(key.clone()).or_default();
                if !recent.first().is_some_and(|item| item.same_item(&result)) {
                    recent.retain(|old| !old.same_item(&result));
                    recent.insert(0, *result);
                    recent.truncate(12);
                    state.search.recent.clone_from(recent);
                    save_config_in_background(event_tx, config, "save recent search results");
                }
            }
        }
        SettingsAction::SetColumnGrid { kind, grid } => {
            let key = kind.preference_key().to_owned();
            state.column_grids.insert(key.clone(), grid);
            config.ui.column_grids.insert(key, grid);
            save_config_in_background(event_tx, config, "save column grid preference");
        }
        SettingsAction::RememberDatedAlbumSort {
            kind,
            mode,
            ascending,
        } => {
            let key = kind.preference_key().to_owned();
            let preference = crate::config::DatedAlbumSort { mode, ascending };
            if config.ui.dated_album_sorts.insert(key, preference) != Some(preference) {
                save_config_in_background(event_tx, config, "save dated album sort");
            }
        }
        SettingsAction::SetColumnArtworkSize { kind, size } => {
            let key = kind.preference_key().to_owned();
            let size = size.min(crate::app::view_options::MAX_GRID_ARTWORK_SIZE);
            state.column_artwork_sizes.insert(key.clone(), size);
            config.ui.column_artwork_sizes.insert(key, size);
            save_config_in_background(event_tx, config, "save artwork size");
        }
        SettingsAction::ResetViewPreferences => {
            reset_view_preferences(state, config);
            if state.list_filter.active {
                let index = state.list_filter.column;
                follow_ups.extend(crate::app::filtering::refresh_column(state, index));
            }
            save_config_in_background(event_tx, config, "reset view preferences");
        }
        SettingsAction::SetArtistGrid(grid) => {
            state.artist_grid = grid;
            config.ui.artist_grid = grid;
            save_config_in_background(event_tx, config, "save artist grid preference");
        }
        SettingsAction::SetAlbumGrid(grid) => {
            state.column_grids.insert("albums".into(), grid);
            config.ui.column_grids.insert("albums".into(), grid);
            save_config_in_background(event_tx, config, "save album grid preference");
        }
        SettingsAction::SetShowCompilationOnlyArtists(show) => {
            config.ui.show_compilation_only_artists = show;
            state.set_compilation_artists_visible(show);
            save_config_in_background(event_tx, config, "save artist view options");
        }
        SettingsAction::SetRemixAllowSameArtist(allowed) => {
            if state.remix_allow_same_artist != allowed {
                state.sources.nav_tasks.remove("remix");
                state.remix_allow_same_artist = allowed;
                config.ui.remix_allow_same_artist = allowed;
                save_config_in_background(event_tx, config, "save queue tools preference");
                state.set_status("Queue tools preference updated".into());
            }
        }
        SettingsAction::OpenSettings => {
            follow_ups.push(crate::app::action::SearchAction::ManageLibraries.into());
            follow_ups.push(SettingsAction::RefreshCacheStats.into());
        }
        SettingsAction::SetTranscodeBitrate(bitrate) => {
            if crate::app::preferences::TRANSCODE_BITRATES.contains(&bitrate) {
                state.transcode_kbps = bitrate;
                config.playback.transcode_kbps = bitrate;
                save_config_in_background(event_tx, config, "save transcode preference");
                state.set_status(if bitrate == 0 {
                    "Streaming: original file, starting with the next track".into()
                } else {
                    format!("Streaming: up to {bitrate} kbps, starting with the next track")
                });
            }
        }
        SettingsAction::ActivatePreference(item) => {
            if state
                .textamp_settings_for(crate::app::preferences::page_for(item))
                .contains(&item)
            {
                follow_ups.extend(apply_preference(event_tx, state, config, item));
            }
        }
        SettingsAction::ReadActivityHistory => {
            let tx = event_tx.clone();
            crate::app::tasks::spawn_blocking(move || {
                let text = crate::util::activity_history_text();
                let _ = tx.blocking_send(Event::Effect(
                    SettingsAction::ActivityHistoryLoaded(text.into()).into(),
                ));
            });
        }
        SettingsAction::ActivityHistoryLoaded(text) => {
            state.settings_state.activity_history = Some(text)
        }
        SettingsAction::SettingsSelect => match state.settings_state.section {
            SettingsSection::Textamp
                if state.settings_state.page == crate::app::state::SettingsPage::Caches =>
            {
                if let Some(choice) = crate::app::sources::library_choices(state)
                    .into_iter()
                    .nth(state.settings_state.item_index)
                {
                    use crate::app::sources::{
                        dialogs::Dialog,
                        options::{self, OptionsPage},
                    };
                    follow_ups.extend(options::open(choice, state));
                    if let Some(Dialog::Library(options)) = state.popups.library_dialog_mut() {
                        options.set_page(OptionsPage::Cache);
                    }
                }
            }
            SettingsSection::Textamp => {
                let Some(item) = state
                    .textamp_settings()
                    .get(state.settings_state.item_index)
                    .copied()
                else {
                    return Ok(vec![]);
                };
                follow_ups.extend(apply_preference(event_tx, state, config, item));
            }
            SettingsSection::Libraries => {
                follow_ups.push(crate::app::action::SearchAction::ManageLibraries.into())
            }
            SettingsSection::About => {
                if !state.settings_state.activity_open
                    && crate::app::state::SettingsState::activate_artwork(
                        &mut state.settings_state.about_taps,
                    )
                {
                    state.settings_state.activity_open = true;
                    state.settings_state.activity_history = None;
                    state.settings_state.scroll = 0;
                    follow_ups.push(SettingsAction::ReadActivityHistory.into());
                }
            }
        },

        SettingsAction::SaveSettings => {
            save_config_in_background(event_tx, config, "save library selection");
        }
        SettingsAction::SaveColumnArtwork {
            library_key,
            column_key,
            visible,
        } => {
            if let Some(column_key) = column_key {
                config.set_column_artwork(&library_key, &column_key, visible);
                if state.active_library.as_ref() == Some(&library_key) {
                    state.artwork.column_visibility.insert(column_key, visible);
                }
            }
            follow_ups.push(SettingsAction::SaveSettings.into());
        }
        SettingsAction::ManageLibrary(choice) => {
            follow_ups.extend(crate::app::sources::options::open(choice, state));
        }
        SettingsAction::RescanSourceCache(choice) => {
            crate::app::sources::cache::start(choice, true, state, event_tx);
        }
        SettingsAction::SourceCacheScanned {
            choice,
            request,
            manual,
            result,
        } => {
            if !crate::app::sources::cache::completed(&choice, request, &result, state) {
                return Ok(vec![]);
            }
            if let Ok(scan) = &result
                && let Some(radio) = &scan.folder_radio
                && crate::app::sources::cache::active(&choice, state)
            {
                state
                    .library
                    .folder_radio
                    .remove_paths(&scan.removed_folder_tracks);
                state
                    .library
                    .folder_radio
                    .albums
                    .extend(radio.albums.clone());
                state.library.missing_folder_covers.clear();
                crate::app::sources::radio::load_folder_stations(state);
            }
            if result.is_ok() && manual && crate::app::sources::cache::active(&choice, state) {
                state.sources.listing = None;
                state.sources.list_id = state.sources.list_id.wrapping_add(1);
                if state.sources.active.navidrome().is_some() {
                    state
                        .sources
                        .nav_tasks
                        .remove(crate::app::sources::audiomuse::SYNC_SLOT);
                    let analysis_failed = result.as_ref().is_ok_and(|scan| scan.warning.is_some());
                    if !analysis_failed {
                        state.sources.audiomuse.snapshot = None;
                    }
                    state.sources.audiomuse.refresh_failed = analysis_failed;
                    state.cache_mgmt.category_timestamps.clear();
                    state.cache_mgmt.failures.clear();
                    crate::app::sources::navidrome::open(state, event_tx);
                } else {
                    follow_ups.push(crate::app::action::FolderAction::LoadFolderRoot.into());
                }
            }
            if let Ok(crate::app::sources::cache::ScanResult {
                warning: Some(warning),
                ..
            }) = &result
                && manual
            {
                state.set_error(format!("Catalog refreshed; {warning}"));
            }
            if let Err(error) = result {
                if manual {
                    state.set_error(format!("Re-scan {}: {error}", choice.label()));
                } else {
                    tracing::warn!("Library cache scan: {error}");
                }
            }
            follow_ups.push(SettingsAction::RefreshCacheStats.into());
        }
        SettingsAction::ClearSourceCache(choice) => {
            crate::app::sources::cache::clear(choice, state, event_tx);
        }
        SettingsAction::SourceCacheCleared {
            choice,
            request,
            result,
        } => {
            if !crate::app::sources::cache::cleared(&choice, request, &result, state) {
                return Ok(vec![]);
            }
            match result {
                Ok(count) => state.set_status(format!("Cleared {count} cache files")),
                Err(error) => state.set_error(format!("Clear {} cache: {error}", choice.label())),
            }
            follow_ups.push(SettingsAction::RefreshCacheStats.into());
        }
        SettingsAction::CacheSizes {
            catalog_sync_times,
            request,
            entries,
            artwork,
        } => {
            if request == state.settings_state.cache_request {
                state.settings_state.cache_task = None;
                state.settings_state.catalog_sync_times = catalog_sync_times;
                state.settings_state.cache_entries = entries;
                state.settings_state.artwork_cache_entries = artwork
                    .into_iter()
                    .map(|(key, count, bytes)| (key, (count, bytes)))
                    .collect();
            }
        }
        SettingsAction::ClearArtworkCache(choice) => {
            let keys = choice.artwork_cache_keys();
            if keys.is_empty() {
                return Ok(vec![]);
            }
            if choice.active(state) {
                state.sources.nav_tasks.remove("artwork");
                state.sources.nav_tasks.remove("art-grid");
                state.artwork.clear_grid_art();
                state.artwork.current_data = None;
                state.artwork.current_thumb = None;
                state.artwork.fetch = crate::app::state::ArtworkFetch::Idle;
            }
            crate::app::sources::cache::cancel(&choice, state);
            state.set_status(format!("Clearing artwork for {}...", choice.label()));
            let tx = event_tx.clone();
            crate::app::tasks::spawn_blocking(move || {
                let removed = keys
                    .iter()
                    .map(|key| crate::media::ArtworkCache::for_library(key).clear_all())
                    .sum();
                let _ = tx.blocking_send(Event::Effect(
                    SettingsAction::ArtworkCacheCleared { choice, removed }.into(),
                ));
            });
        }
        SettingsAction::ArtworkCacheCleared { choice, removed } => {
            tracing::info!("Cleared {} artwork cache files", removed);
            if choice.active(state) {
                apply_artwork_cache_clear(removed, state);
                if state.sources.active.navidrome().is_some() && state.current_track().is_some() {
                    follow_ups.push(crate::app::action::SystemAction::LoadArtwork.into());
                }
            } else {
                state.set_status(format!(
                    "Cleared {removed} artwork files for {}",
                    choice.label()
                ));
            }
            follow_ups.push(SettingsAction::RefreshCacheStats.into());
        }
        SettingsAction::RefreshCacheStats => {
            state.settings_state.cache_request = state.settings_state.cache_request.wrapping_add(1);
            let request = state.settings_state.cache_request;
            let choices = crate::app::sources::library_choices(state);
            let event_tx = event_tx.clone();
            let task = crate::app::tasks::spawn_blocking(move || {
                let artwork = choices
                    .iter()
                    .filter_map(|choice| {
                        choice.artwork_key().map(|key| {
                            let (count, bytes) = choice
                                .artwork_cache_keys()
                                .iter()
                                .map(|key| crate::media::ArtworkCache::for_library(key).stats())
                                .fold((0, 0), |(count, bytes), (n, size)| {
                                    (count + n, bytes + size)
                                });
                            (key, count, bytes)
                        })
                    })
                    .collect();
                let mut catalog_sync_times = std::collections::HashMap::new();
                let entries = choices
                    .into_iter()
                    .map(|choice| {
                        let bytes = choice
                            .cache_stores()
                            .and_then(|stores| {
                                if matches!(
                                    &choice,
                                    crate::app::sources::LibraryChoice::Navidrome { .. }
                                ) && let Some(key) = choice.artwork_key()
                                    && let Some(time) = stores
                                        .first()
                                        .and_then(|s| s.ticket("catalog").stored_timestamp())
                                {
                                    catalog_sync_times.insert(key, time);
                                }
                                stores.iter().map(|store| store.bytes()).sum()
                            })
                            .map_err(|e| e.to_string());
                        (choice, bytes)
                    })
                    .collect();
                let _ = event_tx.blocking_send(Event::Effect(
                    SettingsAction::CacheSizes {
                        catalog_sync_times,
                        request,
                        entries,
                        artwork,
                    }
                    .into(),
                ));
            });
            state.settings_state.cache_task = Some(crate::app::tasks::TaskLease::new(&task));
        }

        SettingsAction::AdventureComplete(tracks) => {
            let tracks = match crate::services::sonic_adventure::unique_artists(tracks) {
                Ok(tracks) => tracks,
                Err(error) => {
                    state.set_error(error.to_string());
                    return Ok(vec![]);
                }
            };
            // Clear radio state if switching from radio mode
            if state.playback_mode == PlaybackMode::Radio {
                state.radio.clear();
            }
            state.queue.tracks = tracks;
            state.queue.index = Some(0);
            state.queue.original.clear();
            state.queue.sort_mode = QueueSortMode::QueueOrder;
            state.set_playback_mode(PlaybackMode::Queue);
            state.set_view(View::Queue);
            helpers::play_current_track(event_tx, state, audio);
        }

        SettingsAction::AdventureGenerated { request_id, result } => {
            use crate::app::state::JourneyStage;
            let Some(launcher) = state.popups.adventure_launcher_mut() else {
                return Ok(vec![]);
            };
            if !matches!(launcher.stage, JourneyStage::Generating { request_id: active } if active == request_id)
            {
                return Ok(vec![]);
            }
            let result = result.and_then(|tracks| {
                crate::services::sonic_adventure::unique_artists(tracks).map_err(|error| {
                    crate::app::action::AsyncError {
                        message: error.to_string(),
                    }
                })
            });
            launcher.stage = match result {
                Ok(tracks) if tracks.len() > 2 => JourneyStage::Ready(tracks),
                Ok(_) => JourneyStage::Failed(
                    "No route found. Try tracks with more sonic analysis data.".into(),
                ),
                Err(error) => JourneyStage::Failed(error.message),
            };
            launcher.loading = false;
            launcher.item_index = 0;
        }
        SettingsAction::ToggleExternalSearchService(target) => {
            use crate::services::external_search::SearchTarget;
            match target {
                SearchTarget::AppleMusic => {
                    config.ui.enable_apple_music_search = !config.ui.enable_apple_music_search;
                    state.external_search.apple_music = config.ui.enable_apple_music_search;
                }
                SearchTarget::Spotify => {
                    config.ui.enable_spotify_search = !config.ui.enable_spotify_search;
                    state.external_search.spotify = config.ui.enable_spotify_search;
                }
                SearchTarget::YouTube => {
                    config.ui.enable_youtube_search = !config.ui.enable_youtube_search;
                    state.external_search.youtube = config.ui.enable_youtube_search;
                }
            }
            follow_ups.push(SettingsAction::SaveSettings.into());
        }
        SettingsAction::ToggleSectionVisibility(section) => {
            use crate::app::state::SidebarSection;
            match section {
                SidebarSection::Category(c) => {
                    if state.hidden_sections.contains(&c) {
                        state.hidden_sections.retain(|s| *s != c);
                    } else {
                        state.hidden_sections.push(c);
                    }
                }
                SidebarSection::Collection(c) => {
                    if state.hidden_collections.contains(&c) {
                        state.hidden_collections.retain(|s| *s != c);
                    } else {
                        state.hidden_collections.push(c);
                    }
                }
            }
            // If the active category was just hidden, fall back to the
            // first visible section.
            if state.hidden_sections.contains(&state.browse_category)
                || state
                    .sources
                    .nav_collection
                    .is_some_and(|c| state.hidden_collections.contains(&c))
            {
                let fallback = state
                    .sidebar_sections()
                    .into_iter()
                    .find_map(|s| match s {
                        SidebarSection::Category(c) if !s.hidden(state) => Some(c),
                        _ => None,
                    })
                    .unwrap_or(state.browse_category);
                state.set_browse_category(fallback, false);
            }
            state.category_column_index = state.row_index_for_category(state.browse_category);
            state.scroll.category = None;
            config.ui.hidden_sections = state.hidden_sections.clone();
            config.ui.hidden_collections = state.hidden_collections.clone();
            follow_ups.push(SettingsAction::SaveSettings.into());
        }
        SettingsAction::SavePlaylistView {
            library_key,
            playlist_key,
            view,
        } => {
            config.set_playlist_view(&library_key, &playlist_key, view);
            // Mirror the change onto AppState so event handlers
            // (which don't get &Config) see the latest value.
            let lib = state.playlist_views.entry(library_key.clone()).or_default();
            if view.is_default() {
                lib.remove(&playlist_key);
                if lib.is_empty() {
                    state.playlist_views.remove(&library_key);
                }
            } else {
                lib.insert(playlist_key.clone(), view);
            }
            follow_ups.push(SettingsAction::SaveSettings.into());
        }
        SettingsAction::PrunePlaylistViews {
            library_key,
            live_playlist_keys,
        } => {
            // Persist only if pruning changes the saved playlist preferences.
            let before = config
                .ui
                .library_view_settings
                .get(&library_key)
                .map(|l| l.playlists.len())
                .unwrap_or(0);
            config.prune_stale_playlist_views(&library_key, &live_playlist_keys);
            let after = config
                .ui
                .library_view_settings
                .get(&library_key)
                .map(|l| l.playlists.len())
                .unwrap_or(0);
            // Mirror the prune onto AppState.
            if let Some(lib) = state.playlist_views.get_mut(&library_key) {
                lib.retain(|k, _| live_playlist_keys.contains(k));
                if lib.is_empty() {
                    state.playlist_views.remove(&library_key);
                }
            }
            if before != after {
                follow_ups.push(SettingsAction::SaveSettings.into());
            }
        }
        SettingsAction::ArtistRadioComplete(outcome) => {
            if outcome.items.is_empty() {
                if let Some(error) = outcome.first_error {
                    state.set_error(error.message.clone());
                } else {
                    state.set_error(
                        "Artist radio: the selected artists have no playable tracks".to_string(),
                    );
                }
                return Ok(vec![]);
            }
            // Clear radio state if switching from radio mode
            if state.playback_mode == PlaybackMode::Radio {
                state.radio.clear();
            }
            let count = outcome.items.len();
            state.queue.tracks = outcome.items;
            state.queue.index = Some(0);
            state.queue.selected.clear();
            state.queue.original.clear();
            state.queue.sort_mode = QueueSortMode::QueueOrder;
            state.set_playback_mode(PlaybackMode::Queue);
            state.list_state.queue_index = 0;
            state.set_view(View::Queue);
            if outcome.failed > 0 {
                state.set_status(format!(
                    "Artist radio: {} tracks; {} of {} artist requests failed",
                    count, outcome.failed, outcome.attempted
                ));
            } else {
                state.set_status(format!("Artist radio: {} tracks", count));
            }
            helpers::play_current_track(event_tx, state, audio);
        }
    }
    Ok(follow_ups)
}

fn apply_preference(
    event_tx: &mpsc::Sender<Event>,
    state: &mut AppState,
    config: &mut Config,
    item: crate::app::state::TextampSetting,
) -> Vec<Action> {
    use crate::app::state::TextampSetting;
    let mut follow_ups = Vec::new();
    match item {
        TextampSetting::Presentation(mode) => {
            if !state.windowed_presentation.can_activate(mode) {
                return follow_ups;
            }
            follow_ups.push(crate::app::action::NavigationAction::SwitchPresentation(mode).into());
        }
        TextampSetting::LibraryRootVisible(root) => follow_ups.push(
            SettingsAction::SetLibraryRootVisible {
                root,
                visible: !crate::app::sidebar::library_root_visible(state, root),
            }
            .into(),
        ),
        TextampSetting::SinglesTrackLimit => {
            state
                .popups
                .set_input_dialog(Some(crate::app::state::InputDialog {
                    title: "Singles: maximum tracks (1–1000)".into(),
                    input: state.singles_track_limit.to_string().into(),
                    action_type: crate::app::state::InputDialogAction::SinglesTrackLimit,
                }));
        }
        TextampSetting::RemixAllowSameArtist => {
            follow_ups.push(
                SettingsAction::SetRemixAllowSameArtist(!state.remix_allow_same_artist).into(),
            );
        }
        TextampSetting::Theme(name) => {
            state.theme = name;
            state.set_status(format!("Theme: {}", name.display_name()));
            config.ui.theme = name.config_name().to_string();
            save_config_in_background(event_tx, config, "save theme preference");
        }
        TextampSetting::Artwork(mode) => {
            state.artwork.mode = mode;
            if let Some(key) = state.active_library.as_deref() {
                config.set_artwork_mode(key, mode);
                state.set_status(format!("Artwork rendering: {}", mode.name()));
                save_config_in_background(event_tx, config, "save artwork preference");
            }
        }
        TextampSetting::Transcode => {
            let options = crate::app::preferences::TRANSCODE_BITRATES;
            let current = options
                .iter()
                .position(|&v| v == state.transcode_kbps)
                .unwrap_or(0);
            let next = options[(current + 1) % options.len()];
            follow_ups.push(SettingsAction::SetTranscodeBitrate(next).into());
        }
        TextampSetting::Sidebar(section) => {
            follow_ups.push(SettingsAction::ToggleSectionVisibility(section).into());
        }
        TextampSetting::WebSearch(provider) => {
            state.web_search_provider = provider;
            config.ui.web_search_provider = provider;
            save_config_in_background(event_tx, config, "save browser search preference");
        }
        TextampSetting::ExternalSearch(target) => {
            follow_ups.push(SettingsAction::ToggleExternalSearchService(target).into())
        }
    }
    follow_ups
}

#[cfg(test)]
mod reset_view_tests {
    use super::*;
    use crate::app::state::{ArtworkMode, BrowseColumn, BrowseItem, ColumnSortMode, DockedQueue};
    use crate::library::models::Track;

    #[test]
    fn reset_view_restores_two_libraries_and_preserves_playback_and_theme() {
        let mut fresh = Config::default();
        fresh.default_folder_source = Some("two".into());
        fresh.ui.theme = "brushed-aluminum".into();
        fresh.playback.transcode_kbps = 192;
        let mut config = fresh.clone();
        config.set_artwork_mode("one", ArtworkMode::Braille);
        config.set_artwork_mode("two", ArtworkMode::Halfblocks);
        config.set_column_artwork("one", "artists", true);
        config.set_column_artwork("two", "albums", false);
        config.ui.hidden_sections.clear();
        config.ui.desktop_collapsed_sections.push("Library".into());
        config.ui.column_grids.insert("artists".into(), true);
        config.ui.column_artwork_sizes.insert("albums".into(), 2);
        config.ui.dated_album_sorts.insert(
            "played-albums".into(),
            crate::config::DatedAlbumSort {
                mode: ColumnSortMode::ByTitle,
                ascending: true,
            },
        );
        config.ui.show_compilation_only_artists = true;
        let mut state = AppState::new();
        state.active_library = Some("two".into());
        state.queue.tracks.push(Track {
            title: "Current song".into(),
            ..Default::default()
        });
        state.queue.index = Some(0);
        state.playback.position_ms = 1850;
        state.docked_queue = DockedQueue::History;
        state.show_compilation_only_artists = true;
        let tracks = ["Zebra", "Air"].map(|title| Track {
            title: title.into(),
            rating_key: title.into(),
            ..Default::default()
        });
        let mut column = BrowseColumn::new_with_tracks(
            "Recently Played",
            BrowseItem::from_tracks(&tracks),
            Vec::from(tracks),
        );
        column.last_played_order = Some(vec!["Zebra".into(), "Air".into()]);
        column.apply_sort(ColumnSortMode::ByTitle);
        state.artist_nav.columns = vec![column];

        reset_view_preferences(&mut state, &mut config);
        let restored: Config = toml::from_str(&toml::to_string(&config).unwrap()).unwrap();
        assert_eq!(
            toml::to_string(&restored).unwrap(),
            toml::to_string(&fresh).unwrap()
        );
        assert_eq!(state.active_library.as_deref(), Some("two"));
        assert_eq!(state.queue.tracks[0].title, "Current song");
        assert_eq!(state.queue.index, Some(0));
        assert_eq!(state.playback.position_ms, 1850);
        assert_eq!(state.docked_queue, DockedQueue::History);
        let column = &state.artist_nav.columns[0];
        assert_eq!(column.sort_mode, ColumnSortMode::ByLastPlayed);
        assert!(!column.sort_ascending);
        assert_eq!(column.items[0].title(), "Zebra");
    }
}
