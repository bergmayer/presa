use super::*;

pub(crate) mod streaming;
use crate::library::catalog::{Album, Artist, Playlist};
use crate::library::models::Genre;
use crate::library::track::Track;

pub type Catalog = CatalogSnapshot<Vec<Track>>;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct CatalogSnapshot<T> {
    #[serde(default)]
    separate_artist_credits: bool,
    #[serde(default)]
    pub(crate) observed_before: u64,
    artists: Vec<Artist>,
    pub(crate) albums: Vec<Album>,
    tracks: T,
    pub(crate) playlists: Vec<Playlist>,
    libraries: Vec<crate::navidrome::MusicFolder>,
    extensions: std::collections::HashSet<String>,
}

impl<T> CatalogSnapshot<T> {
    fn with_tracks<U>(self, tracks: U) -> CatalogSnapshot<U> {
        CatalogSnapshot {
            separate_artist_credits: self.separate_artist_credits,
            observed_before: self.observed_before,
            artists: self.artists,
            albums: self.albums,
            tracks,
            playlists: self.playlists,
            libraries: self.libraries,
            extensions: self.extensions,
        }
    }
}

/// Catalog and derived browsing data arrive together, under the same request guard.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct PreparedCatalog {
    catalog: Catalog,
    artists: crate::services::compilations::ArtistIndex,
    lookup: crate::services::catalog_lookup::TrackLookup,
    #[serde(skip)]
    availability: crate::services::radio::Availability,
}

impl PreparedCatalog {
    fn browse(&self) -> Self {
        Self {
            catalog: Catalog {
                separate_artist_credits: self.catalog.separate_artist_credits,
                observed_before: self.catalog.observed_before,
                artists: self.catalog.artists.clone(),
                albums: self.catalog.albums.clone(),
                playlists: self.catalog.playlists.clone(),
                libraries: self.catalog.libraries.clone(),
                extensions: self.catalog.extensions.clone(),
                tracks: self.catalog.tracks.iter().take(500).cloned().collect(),
            },
            artists: self.artists.clone(),
            lookup: Default::default(),
            availability: Default::default(),
        }
    }
    pub(crate) fn save_browse(
        &self,
        ticket: Option<crate::library::cache::Ticket>,
        timestamp: u64,
    ) {
        let Some(ticket) = ticket else {
            return;
        };
        // Serialize references so publishing the compact cache does not clone the artist index.
        #[derive(serde::Serialize)]
        struct BrowseMetadata<'a> {
            separate_artist_credits: bool,
            observed_before: u64,
            artists: &'a [Artist],
            albums: &'a [Album],
            tracks: &'a [Track],
            playlists: &'a [Playlist],
            libraries: &'a [crate::navidrome::MusicFolder],
            extensions: &'a std::collections::HashSet<String>,
        }
        #[derive(serde::Serialize)]
        struct BrowseSnapshot<'a> {
            catalog: BrowseMetadata<'a>,
            artists: &'a crate::services::compilations::ArtistIndex,
            lookup: crate::services::catalog_lookup::TrackLookup,
        }
        let catalog = &self.catalog;
        let snapshot = BrowseSnapshot {
            catalog: BrowseMetadata {
                separate_artist_credits: catalog.separate_artist_credits,
                observed_before: catalog.observed_before,
                artists: &catalog.artists,
                albums: &catalog.albums,
                tracks: &catalog.tracks[..catalog.tracks.len().min(500)],
                playlists: &catalog.playlists,
                libraries: &catalog.libraries,
                extensions: &catalog.extensions,
            },
            artists: &self.artists,
            lookup: Default::default(),
        };
        if let Err(error) = ticket.write_at(&snapshot, timestamp) {
            tracing::warn!(%error, "Save browse catalog cache");
        }
    }
}

fn read_browse_catalog(
    ticket: &crate::library::cache::Ticket,
    legacy: Option<(crate::library::cache::Ticket, String)>,
) -> anyhow::Result<Option<crate::library::cache::Hit<PreparedCatalog>>> {
    let ttl = crate::library::cache::REFRESH_INTERVAL;
    let mut hit = ticket
        .read::<PreparedCatalog>(ttl)?
        .filter(|hit| hit.value.catalog.separate_artist_credits);
    if hit.is_none()
        && let Some((legacy, folder)) = legacy
    {
        hit = legacy.read::<PreparedCatalog>(ttl)?.filter(|hit| {
            hit.value.catalog.separate_artist_credits
                && matches!(hit.value.catalog.libraries.as_slice(), [only] if only.id == folder)
        });
    }
    if let Some(hit) = &mut hit {
        // Older browse snapshots contain the complete album and guest indexes,
        // even though they retain only the first 500 tracks.
        let index = &mut hit.value.artists.compilations;
        if index.guest_only_keys.is_empty() && !index.guest_albums.is_empty() {
            index
                .guest_only_keys
                .extend(index.guest_albums.keys().cloned());
            for album in &hit.value.catalog.albums {
                if !album.is_compilation_candidate()
                    && let Some(owner) = &album.parent_rating_key
                {
                    index.guest_only_keys.remove(owner);
                }
            }
            for owner in index.single_artist.keys() {
                index.guest_only_keys.remove(owner);
            }
        }
    }
    Ok(hit)
}

fn read_catalog(
    ticket: &crate::library::cache::Ticket,
    legacy: Option<(crate::library::cache::Ticket, String)>,
) -> anyhow::Result<Option<crate::library::cache::Hit<Catalog>>> {
    let ttl = crate::library::cache::REFRESH_INTERVAL;
    if let Some(hit) = ticket.read(ttl)? {
        return Ok(Some(hit));
    }
    let Some((legacy, folder)) = legacy else {
        return Ok(None);
    };
    let hit = legacy
        .read::<Catalog>(ttl)?
        .filter(|hit| matches!(hit.value.libraries.as_slice(), [only] if only.id == folder));
    if let Some(hit) = &hit
        && let Err(error) = ticket.write_at(&hit.value, hit.timestamp)
    {
        tracing::warn!("Migrate Navidrome cache: {error}");
    }
    Ok(hit)
}

/// Show the available legacy catalogs offline while an unfiltered account refresh runs.
fn read_folder_catalogs(
    tickets: Vec<crate::library::cache::Ticket>,
) -> Option<crate::library::cache::Hit<Catalog>> {
    let mut combined: Option<Catalog> = None;
    let mut tickets: Vec<_> = tickets
        .into_iter()
        .filter_map(|ticket| Some((ticket.stored_timestamp()?, ticket)))
        .collect();
    tickets.sort_by_key(|(time, _)| std::cmp::Reverse(*time));
    for (_, ticket) in tickets {
        match ticket.read::<Catalog>(crate::library::cache::REFRESH_INTERVAL) {
            Ok(Some(hit)) => {
                if let Some(catalog) = &mut combined {
                    catalog.artists.extend(hit.value.artists);
                    catalog.albums.extend(hit.value.albums);
                    catalog.tracks.extend(hit.value.tracks);
                    // Playlists are account-wide even in a folder-scoped catalog.
                } else {
                    combined = Some(hit.value);
                }
            }
            Ok(None) => {}
            Err(error) => tracing::warn!(%error, "Read legacy Navidrome folder catalog"),
        }
    }
    let mut catalog = combined?;
    let mut seen = std::collections::HashSet::new();
    catalog
        .artists
        .retain(|row| seen.insert(row.rating_key.clone()));
    seen.clear();
    catalog
        .albums
        .retain(|row| seen.insert(row.rating_key.clone()));
    seen.clear();
    catalog
        .tracks
        .retain(|row| seen.insert(row.rating_key.clone()));
    catalog.observed_before = 0;
    Some(crate::library::cache::Hit {
        value: catalog,
        stale: true,
        timestamp: 0,
    })
}

pub fn load(state: &mut AppState, tx: &mpsc::Sender<Event>) {
    start(state, tx, true, None);
}
pub fn open(state: &mut AppState, tx: &mpsc::Sender<Event>) {
    let category = crate::app::state::RefreshCategory::Artists;
    if state.sources.listing.is_some() {
        return;
    }
    if let Some(failure) = state.cache_mgmt.failures.get(&category) {
        if failure
            .retry_at
            .is_none_or(|time| std::time::Instant::now() < time)
        {
            return;
        }
    } else if state
        .cache_mgmt
        .category_timestamps
        .get(&category)
        .is_some_and(|timestamp| {
            !crate::library::cache::refresh_due(*timestamp, crate::library::cache::now())
        })
    {
        return;
    }
    // A warm refresh can skip decompressing and rebuilding the same disk catalog.
    let ready = matches!(
        state.library.catalog_loading,
        crate::app::catalog_loading::State::Ready
    ) && state.cache_mgmt.category_timestamps.contains_key(&category);
    start(state, tx, ready, None);
}
pub(crate) fn reload_saved(state: &mut AppState, tx: &mpsc::Sender<Event>) {
    // The complete replacement is on disk. Keep visible albums, detail rows and playback
    // while the worker rebuilds the full track index without retaining its predecessor.
    state.sources.nav_tasks.remove("search-index");
    state.sources.nav_tasks.remove("catalog-observations");
    state
        .sources
        .nav_tasks
        .remove(super::super::audiomuse::SYNC_SLOT);
    let search = std::mem::take(&mut state.library.search_cache);
    let old = std::mem::take(&mut state.library.all_tracks);
    for nav in [
        &mut state.artist_nav,
        &mut state.tag_nav,
        &mut state.playlist_nav,
    ] {
        for column in &mut nav.columns {
            column.release_catalog_tracks(&old);
        }
    }
    state.jump_history.release_catalog_tracks(&old);
    let lookup = std::mem::take(&mut state.library.track_lookup);
    let availability = std::mem::take(&mut state.library.radio_availability);
    let release =
        crate::app::tasks::spawn_blocking(move || drop((old, search, lookup, availability)));
    if !matches!(
        state.library.catalog_loading,
        crate::app::catalog_loading::State::Browsing { .. }
    ) {
        state.library.catalog_loading =
            crate::app::catalog_loading::State::Browsing { pending: None };
    }
    start(state, tx, false, Some(release));
}

pub fn check_staleness(state: &mut AppState, tx: &mpsc::Sender<Event>) {
    open(state, tx);
}
fn start(
    state: &mut AppState,
    tx: &mpsc::Sender<Event>,
    force: bool,
    releasing: Option<tokio::task::JoinHandle<()>>,
) {
    state.track_pane_similar.retain(|_, result| result.is_ok());
    let Some(mut session) = state.sources.active.navidrome().cloned() else {
        return;
    };
    if state.notifications.error_target
        == Some(crate::app::state::NotificationTarget::RefreshLibrary)
    {
        state.clear_error();
    }
    let restore_browse = releasing.is_none()
        && !matches!(
            state.library.catalog_loading,
            crate::app::catalog_loading::State::Ready
        );
    if restore_browse {
        state.library.catalog_preview_tracks = None;
        state.library.catalog_loading =
            crate::app::catalog_loading::State::Browsing { pending: None };
    }
    state.sources.listing = None;
    state.sources.list_id = state.sources.list_id.wrapping_add(1);
    let request_id = state.sources.list_id;
    let generation = state.library_generation;
    state.library_loading = true;
    state.library.artists_loading = true;
    state.library.playlists_loading = true;
    let tx = tx.clone();
    let store = session.cache_store();
    let browse_ticket = store.as_ref().ok().map(|s| s.ticket("browse-catalog-v1"));
    let playlists = store.as_ref().ok().map(|s| s.ticket("playlist-list"));
    let observation_store = store.as_ref().ok().cloned();
    let refresh_failure = store
        .as_ref()
        .ok()
        .map(|s| s.ticket("catalog-refresh-failure"));
    let ticket = store.map(|s| s.ticket("catalog"));
    // A sole legacy folder can supply the entire account catalog.
    let legacy_store = match session.source.libraries.as_slice() {
        [only] if session.client.folder.is_none() => {
            super::super::manager::navidrome_store(&session.source, Some(only.id.clone()))
                .ok()
                .map(|store| (store, only.id.clone()))
        }
        _ => None,
    };
    let folder_catalogs = if session.client.folder.is_none() {
        session
            .source
            .libraries
            .iter()
            .filter_map(|folder| {
                super::super::manager::navidrome_store(&session.source, Some(folder.id.clone()))
                    .ok()
                    .map(|store| store.ticket("catalog"))
            })
            .collect()
    } else {
        Vec::new()
    };
    let legacy = legacy_store
        .as_ref()
        .map(|(store, folder)| (store.ticket("catalog"), folder.clone()));
    let legacy_browse =
        legacy_store.map(|(store, folder)| (store.ticket("browse-catalog-v1"), folder));
    let reading_replacement = releasing.is_some();
    let task = crate::app::tasks::spawn(async move {
        if let Some(releasing) = releasing {
            let _ = releasing.await;
        }
        let started = std::time::Instant::now();
        let mut browse = restore_browse.then(|| BrowseRequest {
            generation,
            request_id,
            events: tx.clone(),
        });
        let ticket = match ticket {
            Ok(ticket) => Some(ticket),
            Err(error) => {
                tracing::warn!("Navidrome cache: {error}");
                None
            }
        };
        let mut restored_browse = None;
        if !force {
            let browse_playlists = playlists.clone();
            if let Some(ticket) = browse_ticket.clone().filter(|_| restore_browse)
                && let Ok(Ok(Some(hit))) = crate::app::tasks::spawn_blocking(move || {
                    let mut hit = read_browse_catalog(&ticket, legacy_browse)?;
                    if let Some(hit) = &mut hit {
                        restore_playlists(
                            browse_playlists.as_ref(),
                            &mut hit.value.catalog.playlists,
                        );
                    }
                    Ok::<_, anyhow::Error>(hit)
                })
                .await
            {
                tracing::info!(
                    elapsed_ms = started.elapsed().as_millis(),
                    artists = hit.value.catalog.artists.len(),
                    albums = hit.value.catalog.albums.len(),
                    "Navidrome browse cache ready"
                );
                restored_browse = Some((
                    hit.timestamp,
                    hit.value.artists.compilations.guest_albums.len(),
                    hit.value.artists.compilations.track_credits.len(),
                    hit.value.artists.joint_artist_names.len(),
                ));
                browse = None;
                let _ = tx
                    .send(Event::Effect(
                        NavAction::BrowseCatalog {
                            generation,
                            request_id,
                            catalog: hit.value,
                        }
                        .into(),
                    ))
                    .await;
            }
            if let Some(ticket) = ticket.clone() {
                let browse_ticket = browse_ticket.clone();
                let failure = refresh_failure.clone();
                match crate::app::tasks::spawn_blocking(move || {
                    read_catalog(&ticket, legacy).map(|hit| {
                        hit.or_else(|| read_folder_catalogs(folder_catalogs))
                            .map(|mut hit| {
                                restore_playlists(playlists.as_ref(), &mut hit.value.playlists);
                                let value = hit.value.prepare();
                                // Refresh older compact snapshots that lack guest appearances.
                                if hit.timestamp != 0
                                    && restored_browse
                                        != Some((
                                            hit.timestamp,
                                            value.artists.compilations.guest_albums.len(),
                                            value.artists.compilations.track_credits.len(),
                                            value.artists.joint_artist_names.len(),
                                        ))
                                {
                                    value.save_browse(browse_ticket, hit.timestamp);
                                }
                                let refresh = !reading_replacement
                                    && hit.stale
                                    && !failure.as_ref().is_some_and(|ticket| {
                                        recently_failed(ticket, hit.timestamp)
                                    });
                                (
                                    crate::library::cache::Hit {
                                        value,
                                        stale: hit.stale,
                                        timestamp: hit.timestamp,
                                    },
                                    refresh,
                                )
                            })
                    })
                })
                .await
                {
                    Ok(Ok(Some((hit, refreshing)))) => {
                        tracing::info!(
                            elapsed_ms = started.elapsed().as_millis(),
                            tracks = hit.value.catalog.tracks.len(),
                            stale = hit.stale,
                            "Navidrome full cache ready"
                        );
                        browse = None;
                        if tx
                            .send(Event::Effect(
                                NavAction::Catalog {
                                    from_cache: !reading_replacement,
                                    generation,
                                    request_id,
                                    refreshing,
                                    timestamp: hit.timestamp,
                                    result: Ok(hit.value),
                                }
                                .into(),
                            ))
                            .await
                            .is_err()
                            || !refreshing
                        {
                            return;
                        }
                    }
                    Ok(Ok(None)) => {}
                    other => tracing::warn!(
                        "Navidrome cache unavailable: {}",
                        match other {
                            Ok(Err(e)) => e.to_string(),
                            Err(e) => e.to_string(),
                            _ => unreachable!(),
                        }
                    ),
                }
            }
        }
        tracing::info!(
            elapsed_ms = started.elapsed().as_millis(),
            "Navidrome network refresh started"
        );
        let result = if reading_replacement {
            Err(anyhow::anyhow!(
                "The saved replacement catalog is unavailable"
            ))
        } else {
            match ticket {
                Some(ticket) => streaming::refresh(&mut session, ticket, browse, false).await,
                None => Err(anyhow::anyhow!("The library cache is unavailable")),
            }
        };
        let error = match result {
            Ok(saved) => {
                if let Some(store) = observation_store {
                    let _ = crate::app::tasks::spawn_blocking(move || {
                        super::observations::compact(&store, saved.catalog.observed_before);
                    })
                    .await;
                }
                let _ = tx
                    .send(Event::Effect(
                        NavAction::ReloadSavedCatalog {
                            generation,
                            request_id,
                        }
                        .into(),
                    ))
                    .await;
                return;
            }
            Err(error) => format!("{error:#}"),
        };
        if let Some(failure) = refresh_failure {
            let _ = crate::app::tasks::spawn_blocking(move || failure.write(&())).await;
        }
        let timestamp = crate::library::cache::now();
        let _ = tx
            .send(Event::Effect(
                NavAction::Catalog {
                    from_cache: false,
                    generation,
                    request_id,
                    refreshing: false,
                    timestamp,
                    result: Err(error),
                }
                .into(),
            ))
            .await;
    });
    state.sources.listing = Some(TaskLease::new(&task));
}

pub(super) const RETRY_INTERVAL: std::time::Duration = std::time::Duration::from_secs(15 * 60);

pub(super) fn schedule_retry(state: &mut AppState) {
    use crate::app::state::{RefreshCategory, RefreshFailure};
    let retry_at = std::time::Instant::now() + RETRY_INTERVAL;
    state.cache_mgmt.failures.insert(
        RefreshCategory::Artists,
        RefreshFailure {
            attempts: 1,
            retry_at: Some(retry_at),
        },
    );
    state.cache_mgmt.next_refresh_check = Some(retry_at);
}

fn recently_failed(ticket: &crate::library::cache::Ticket, catalog_time: u64) -> bool {
    ticket
        .read::<()>(RETRY_INTERVAL)
        .ok()
        .flatten()
        .is_some_and(|failure| !failure.stale && failure.timestamp >= catalog_time)
}

/// The active catalog request may publish browsing metadata before all tracks arrive.
pub(crate) struct BrowseRequest {
    generation: u64,
    request_id: u64,
    events: mpsc::Sender<Event>,
}

async fn metadata(session: &Session, observed_before: u64) -> anyhow::Result<Catalog> {
    let (artists, albums, playlists) = tokio::try_join!(
        session.client.artists(),
        session.client.albums("alphabeticalByName", &[]),
        fetch_playlists(session)
    )?;
    Ok(Catalog {
        separate_artist_credits: true,
        observed_before,
        artists: artists.into_iter().map(|a| session.artist(a)).collect(),
        albums: albums.into_iter().map(|a| session.album(a)).collect(),
        tracks: vec![],
        playlists,
        libraries: session.source.libraries.clone(),
        extensions: session.extensions.clone(),
    })
}
fn sort_tracks(tracks: &mut [Track]) {
    tracks.sort_unstable_by(|a, b| {
        a.parent_rating_key
            .cmp(&b.parent_rating_key)
            .then_with(|| {
                a.parent_index
                    .unwrap_or(1)
                    .cmp(&b.parent_index.unwrap_or(1))
            })
            .then_with(|| a.index.unwrap_or(0).cmp(&b.index.unwrap_or(0)))
            .then_with(|| a.title.cmp(&b.title))
            .then_with(|| a.rating_key.cmp(&b.rating_key))
    });
}

fn index_music(
    catalog_artists: &mut Vec<Artist>,
    albums: &mut [Album],
    tracks: &[Track],
) -> (
    crate::services::compilations::ArtistIndex,
    crate::services::catalog_lookup::TrackLookup,
) {
    // Observations can rebuild from a previously prepared catalog. Recompute synthetic performers.
    catalog_artists.retain(|artist| !artist.rating_key.starts_with("track_artist:"));
    // Some servers omit album-only artists from getArtists. Resolve the owner
    // from the album record so its other performer credits use the same page.
    let mut names = crate::services::artist_alias_service::build_artist_lookup(
        catalog_artists,
        &std::collections::HashMap::new(),
    );
    let mut ids: std::collections::HashSet<_> = names.values().cloned().collect();
    for album in albums
        .iter_mut()
        .filter(|album| !album.is_compilation_candidate())
    {
        let Some(name) = album
            .parent_title
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty() && !name.eq_ignore_ascii_case("Unknown Artist"))
        else {
            continue;
        };
        let normalized = crate::services::artist_alias_service::normalize_artist_name(name);
        if let Some(id) = names.get(&normalized) {
            if album.parent_rating_key.is_none() {
                album.parent_rating_key = Some(id.clone());
            }
        } else {
            let key = album
                .parent_rating_key
                .clone()
                .filter(|id| !ids.contains(id))
                .unwrap_or_else(|| crate::services::compilations::performer_key(name));
            names.insert(normalized, key.clone());
            ids.insert(key.clone());
            album.parent_rating_key = Some(key.clone());
            catalog_artists.push(Artist {
                rating_key: key,
                title: name.to_owned(),
                ..Default::default()
            });
        }
    }
    let artists =
        crate::services::compilations::ArtistIndex::build(catalog_artists, albums, tracks);
    catalog_artists.retain(|a| {
        !artists
            .joint_artist_names
            .contains(&crate::services::artist_alias_service::normalize_artist_name(&a.title))
    });
    let existing: std::collections::HashSet<_> = catalog_artists
        .iter()
        .map(|a| a.rating_key.clone())
        .collect();
    // Guest and compilation performers may have no album-artist record on the server.
    catalog_artists.extend(
        artists
            .track_artists
            .iter()
            .filter(|a| {
                (artists
                    .compilations
                    .single_artist
                    .contains_key(&a.rating_key)
                    || artists.compilations.artist_map.contains_key(&a.rating_key)
                    || artists
                        .compilations
                        .guest_albums
                        .contains_key(&a.rating_key))
                    && !existing.contains(&a.rating_key)
            })
            .cloned(),
    );
    catalog_artists.sort_by_cached_key(|a| helpers::sort_key(&a.title));
    albums.sort_by_cached_key(|a| helpers::sort_key(&a.title));

    let lookup = crate::services::catalog_lookup::TrackLookup::build(
        catalog_artists,
        &artists.track_artists,
        albums,
        tracks,
        &artists.compilations,
    );
    (artists, lookup)
}
impl Catalog {
    /// Run on a blocking worker when loading either disk or server data.
    pub fn prepare(mut self) -> PreparedCatalog {
        // Streamed snapshots arrive in server page order. The in-memory view uses album order.
        sort_tracks(&mut self.tracks);
        let owners: std::collections::HashMap<_, _> = self
            .albums
            .iter()
            .filter_map(|album| Some((album.rating_key.as_str(), album.parent_title.as_deref()?)))
            .collect();
        for track in &mut self.tracks {
            // Older caches used the track artist as a stand-in for an absent album credit.
            let legacy_fallback =
                !self.separate_artist_credits && track.grandparent_title == track.original_title;
            if (track.grandparent_title.is_none() || legacy_fallback)
                && let Some(owner) = track
                    .parent_rating_key
                    .as_deref()
                    .and_then(|key| owners.get(key))
                && Some(*owner) != track.grandparent_title.as_deref()
            {
                track.grandparent_title = Some((*owner).to_owned());
            }
        }
        self.separate_artist_credits = true;
        let (artists, lookup) = index_music(&mut self.artists, &mut self.albums, &self.tracks);
        self.playlists
            .sort_by_cached_key(|a| helpers::sort_key(&a.title));
        PreparedCatalog {
            availability: crate::services::radio::Availability::build(&self.tracks, &self.albums),
            lookup,
            catalog: self,
            artists,
        }
    }
}

pub fn install(state: &mut AppState, prepared: PreparedCatalog) {
    let PreparedCatalog {
        catalog,
        artists,
        lookup,
        availability,
    } = prepared;
    if let ActiveSource::Navidrome(session) = &mut state.sources.active {
        state.active_library = Some(format!(
            "navidrome:{}:{}",
            session.source.id,
            session.client.folder.as_deref().unwrap_or("all")
        ));
        session.extensions = catalog.extensions;
    }
    state.sources.catalog_observed_before = catalog.observed_before;
    state.library.visited_album_tracks.clear();
    state.replace_playlists(catalog.playlists);
    install_music(
        state,
        PreparedMusic {
            catalog_artists: catalog.artists,
            albums: catalog.albums,
            tracks: catalog.tracks.into(),
            changed_track_albums: vec![],
            artists,
            lookup,
            availability,
        },
    );
    super::radio::load(state);
    state.clear_status();
}

#[derive(Debug, Clone)]
pub struct PreparedMusic {
    catalog_artists: Vec<Artist>,
    albums: Vec<Album>,
    tracks: std::sync::Arc<Vec<Track>>,
    changed_track_albums: Vec<String>,
    artists: crate::services::compilations::ArtistIndex,
    lookup: crate::services::catalog_lookup::TrackLookup,
    availability: crate::services::radio::Availability,
}

impl PreparedMusic {
    pub(super) fn new(
        mut catalog_artists: Vec<Artist>,
        mut albums: Vec<Album>,
        tracks: std::sync::Arc<Vec<Track>>,
        changed_track_albums: Vec<String>,
    ) -> Self {
        let (artists, lookup) = index_music(&mut catalog_artists, &mut albums, &tracks);
        let availability = crate::services::radio::Availability::build(&tracks, &albums);
        Self {
            catalog_artists,
            albums,
            tracks,
            changed_track_albums,
            artists,
            lookup,
            availability,
        }
    }
}

/// A refresh can finish after the user has navigated into a now-deleted release.
pub(super) fn remove_obsolete_album_rows(
    state: &mut AppState,
    removed: &std::collections::HashSet<String>,
) {
    use crate::app::state::{BrowseItem, LibraryRoot, PlayAllRow};
    if removed.is_empty() {
        return;
    }
    state
        .library
        .visited_album_tracks
        .retain(|key, _| !removed.contains(key));
    if state.desktop_library_root == LibraryRoot::Downloads {
        return;
    }
    let nav = &mut state.artist_nav;
    if let Some(index) = nav.columns.iter().position(|column|
        matches!(&column.play_all_row, Some(PlayAllRow::Album { rating_key, .. }) if removed.contains(rating_key))
    ) {
        nav.columns.truncate(index);
        nav.focused_column = nav.focused_column.min(index.saturating_sub(1));
    }
    for column in &mut nav.columns {
        let obsolete = |row: &BrowseItem| matches!(row, BrowseItem::Album { key, .. } if removed.contains(key));
        if column.items.iter().any(obsolete) {
            let items = column
                .items
                .iter()
                .filter(|row| !obsolete(row))
                .cloned()
                .collect();
            column.replace_content(items, column.tracks.clone());
        }
    }
}

pub(super) fn install_music(state: &mut AppState, music: PreparedMusic) {
    let PreparedMusic {
        catalog_artists,
        albums,
        tracks,
        changed_track_albums,
        artists,
        lookup,
        availability,
    } = music;
    state.library.artists_total = catalog_artists.len() as u32;
    state.library.artists = catalog_artists.into();
    state.library.albums = albums.into();
    for key in changed_track_albums {
        if let Some(visited) = state.library.visited_album_tracks.get_mut(&key) {
            *visited = lookup
                .albums
                .get(&key)
                .into_iter()
                .flatten()
                .map(|&row| tracks[row].clone())
                .collect();
        }
    }
    state.library.all_tracks = tracks;
    state.library.track_lookup = lookup;
    state.library.radio_availability = availability.into();
    state.library.audio_mood_cache = Default::default();
    state.library.compilations = artists.compilations;
    state.library.track_artists = artists.track_artists;
    state.library.artist_aliases = std::sync::Arc::new(artists.aliases);
    state.library.album_display_artist = artists.album_display;
    super::album_artists::reconcile_compilation_index(state);
    let items = state.build_artist_root_items();
    if state.desktop_library_root == crate::app::state::LibraryRoot::Singles {
        crate::app::album_collections::refresh_singles(state);
    } else if state.sources.nav_collection.is_none()
        && state.desktop_library_root != crate::app::state::LibraryRoot::Downloads
    {
        state.artist_nav.update_root_items("artists", items);
    }
    if state.desktop_library_root != crate::app::state::LibraryRoot::Downloads {
        use crate::app::state::{AllTracksScope, BrowseItem};
        for index in 1..state.artist_nav.columns.len() {
            let artist = state.artist_nav.columns[index]
                .items
                .iter()
                .find_map(|item| match item {
                    BrowseItem::AllTracks {
                        scope:
                            AllTracksScope::Artist {
                                artist_key,
                                artist_name,
                            },
                        ..
                    } => Some((artist_key.clone(), artist_name.clone())),
                    _ => None,
                });
            if let Some((key, name)) = artist {
                let albums = super::effects::browse::artist_albums(state, &key);
                let items = crate::app::handlers::dispatch_miller::artist_album_items(
                    state, &key, &name, &albums,
                );
                state.artist_nav.columns[index].replace_content(items, vec![]);
            }
        }
    }
    // An aggregate destination may have been opened before cached metadata arrived.
    for column in state.artist_nav.columns.iter_mut().skip(1) {
        if column.title == "all albums" {
            let mut items = crate::app::state::BrowseItem::from_albums(
                &state.library.albums,
                &state.library.album_display_artist,
            );
            items.push(crate::app::state::BrowseItem::AllTracks {
                scope: crate::app::state::AllTracksScope::Library,
                thumb: None,
            });
            column.replace_content(items, vec![]);
        } else if column.title == "all tracks" {
            column.replace_content(
                crate::app::state::BrowseItem::from_tracks(&state.library.all_tracks),
                state.library.all_tracks.clone(),
            );
        }
    }
    state.category_column_index = state
        .category_column_index
        .min(state.category_rows().len().saturating_sub(1));
    state.library.album_genres = std::sync::Arc::new(tags(
        state
            .library
            .albums
            .iter()
            .flat_map(|a| a.genre.iter().map(|g| g.tag.clone())),
    ));
    if state.browse_category == BrowseCategory::AlbumGenres {
        state.tag_nav.update_root_items(
            BrowseCategory::AlbumGenres.name(),
            crate::app::state::BrowseItem::from_genres(&state.library.album_genres),
        );
        state.tag_nav.loading = false;
    }
}
fn tags(values: impl Iterator<Item = String>) -> Vec<Genre> {
    let values: std::collections::BTreeSet<_> = values.collect();
    let mut values: Vec<_> = values.into_iter().collect();
    values.sort_by_cached_key(|name| name.to_lowercase());
    values
        .into_iter()
        .map(|title| Genre {
            key: title.clone(),
            title,

            count: None,
        })
        .collect()
}

/// Playlist edits update this small snapshot independently of the track index.
/// Catalogs without a separate snapshot supply their embedded playlist list.
fn restore_playlists(
    ticket: Option<&crate::library::cache::Ticket>,
    playlists: &mut Vec<Playlist>,
) {
    if let Some(ticket) = ticket {
        match ticket.read(crate::library::cache::REFRESH_INTERVAL) {
            Ok(Some(hit)) => *playlists = hit.value,
            Ok(None) => {}
            Err(error) => tracing::warn!(%error, "Read cached playlist list"),
        }
    }
}

async fn fetch_playlists(session: &Session) -> anyhow::Result<Vec<Playlist>> {
    let ticket = session
        .cache_store()
        .map(|store| store.ticket("playlist-list"));
    let playlists: Vec<_> = session
        .client
        .playlists()
        .await?
        .into_iter()
        .map(|item| session.playlist(item))
        .collect();
    crate::app::tasks::spawn_blocking(move || {
        if let Err(error) = ticket.and_then(|ticket| ticket.write(&playlists)) {
            tracing::warn!(%error, "Persist playlist metadata");
        }
        playlists
    })
    .await
    .map_err(Into::into)
}

pub fn refresh_playlists(state: &mut AppState, tx: &mpsc::Sender<Event>) {
    let Some(session) = state.sources.active.navidrome().cloned() else {
        return;
    };
    effects::spawn(state, tx, "playlist-list", async move {
        let playlists = fetch_playlists(&session).await?;
        Ok(vec![
            crate::app::action::DataAction::PlaylistsLoaded(playlists).into(),
        ])
    });
}

#[cfg(test)]
mod cache_tests {
    use super::*;

    #[test]
    fn recent_refresh_failure_delays_automatic_retry_for_saved_catalog() {
        let dir = tempfile::tempdir().unwrap();
        let ticket = crate::library::cache::Store::at(dir.path().into(), "test")
            .unwrap()
            .ticket("catalog-refresh-failure");
        let now = crate::library::cache::now();
        assert!(!recently_failed(&ticket, 1));
        ticket.write_at(&(), now - 901).unwrap();
        assert!(!recently_failed(&ticket, 1));
        ticket.write_at(&(), now - 2).unwrap();
        assert!(recently_failed(&ticket, 1));
        assert!(!recently_failed(&ticket, now));
    }

    #[test]
    fn album_only_owner_is_reused_for_compilation_credits_after_cache_restore() {
        for owner_id in [Some("rdj".to_owned()), None] {
            let mut catalog: Catalog = serde_json::from_value(serde_json::json!({
                "artists":[],"albums":[],"tracks":[],"playlists":[],"libraries":[],"extensions":[]
            }))
            .unwrap();
            catalog.albums = vec![
                Album {
                    rating_key: "solo".into(),
                    parent_title: Some("Richard D. James".into()),
                    parent_rating_key: owner_id.clone(),
                    ..Default::default()
                },
                Album {
                    rating_key: "mix".into(),
                    parent_title: Some("Various Artists".into()),
                    ..Default::default()
                },
            ];
            catalog.tracks = vec![
                Track {
                    rating_key: "s".into(),
                    parent_rating_key: Some("solo".into()),
                    original_title: Some("AFX".into()),
                    ..Default::default()
                },
                Track {
                    rating_key: "m".into(),
                    parent_rating_key: Some("mix".into()),
                    original_title: Some("Polygon Window; Richard D. James".into()),
                    ..Default::default()
                },
            ];
            let prepared = catalog.prepare().catalog.prepare();
            let key = owner_id
                .as_deref()
                .unwrap_or("track_artist:richard d. james");
            assert_eq!(
                prepared
                    .catalog
                    .artists
                    .iter()
                    .filter(|a| a.title == "Richard D. James")
                    .count(),
                1
            );
            assert_eq!(prepared.artists.compilations.artist_map[key], ["mix"]);
            assert!(!prepared.artists.compilations.artist_keys.contains(key));
            assert_eq!(prepared.lookup.artists[key], [0, 1]);
            assert_eq!(
                prepared.catalog.tracks[0].grandparent_title.as_deref(),
                Some("Richard D. James")
            );
        }
    }

    #[test]
    fn james_guest_credits_link_the_complete_release_and_only_the_credited_recordings() {
        let mut artists = vec![Artist {
            title: "Richard D. James".into(),
            rating_key: "james".into(),
            ..Default::default()
        }];
        let mut albums = ["Seefeel", "Various Artists", "Richard D. James"].map(|owner| Album {
            rating_key: owner.into(),
            parent_title: Some(owner.into()),
            parent_rating_key: Some(owner.into()),
            title: "Pure, Impure".into(),
            subtype: Some("compilation".into()),
            ..Default::default()
        });
        let mut tracks: Vec<_> = (0..11)
            .map(|i| Track {
                rating_key: i.to_string(),
                parent_rating_key: Some("Seefeel".into()),
                original_title: Some("Seefeel".into()),
                title: match i {
                    7 => "Time to Find Me (AFX fast mix)",
                    8 => "Time to Find Me [AFX slow mix]",
                    _ => "Time to Find Me",
                }
                .into(),
                ..Default::default()
            })
            .collect();
        for excluded in ["Various Artists", "Richard D. James"] {
            tracks.push(Track {
                rating_key: excluded.into(),
                parent_rating_key: Some(excluded.into()),
                title: "Song (AFX Remix)".into(),
                original_title: Some(excluded.into()),
                ..Default::default()
            });
        }
        let (index, lookup) = index_music(&mut artists, &mut albums, &tracks);
        let comp = &index.compilations;
        assert_eq!(
            comp.artist_label(&tracks[7]),
            "Seefeel, AFX, Richard D. James"
        );
        assert_eq!(comp.artist_label(&tracks[0]), "Seefeel");
        assert_eq!(comp.track_credits.len(), 2);
        assert_eq!(lookup.albums["Seefeel"].len(), 11);
        for key in ["james", "track_artist:afx"] {
            assert_eq!(
                comp.guest_albums[key].iter().collect::<Vec<_>>(),
                ["Seefeel"]
            );
            assert!(lookup.artists[key].contains(&7) && lookup.artists[key].contains(&8));
            assert!(!lookup.artists[key].contains(&0));
            assert!(artists.iter().any(|a| a.rating_key == key));
        }
        tracks[0].credited_artists = vec!["Polygon Window".into(), "Richard D. James".into()];
        tracks[1].title = "Thinking about AFX".into();
        tracks[2].original_title = Some("Seefeel feat. AFX".into());
        let (index, _) = index_music(&mut artists, &mut albums, &tracks);
        assert_eq!(
            index.compilations.artist_label(&tracks[0]),
            "Seefeel, Polygon Window, Richard D. James"
        );
        assert_eq!(index.compilations.artist_label(&tracks[1]), "Seefeel");
        assert_eq!(
            index.compilations.artist_label(&tracks[2]),
            "Seefeel feat. AFX, Richard D. James"
        );
    }

    #[test]
    fn browse_cache_restores_roots_and_a_bounded_track_preview() {
        let dir = tempfile::tempdir().unwrap();
        let ticket = crate::library::cache::Store::at(dir.path().into(), "browse-fixture")
            .unwrap()
            .ticket("browse-catalog-v1");
        let mut tracks: Vec<_> = (0..500)
            .map(|i| Track {
                rating_key: format!("song-{i}"),
                parent_rating_key: Some("album".into()),
                original_title: Some("Artist".into()),
                ..Default::default()
            })
            .collect();
        tracks.push(Track {
            rating_key: "guest-song".into(),
            parent_rating_key: Some("album".into()),
            original_title: Some("Artist & Guest".into()),
            joint_artists: vec!["Artist".into(), "Guest".into()],
            ..Default::default()
        });
        let catalog = Catalog {
            separate_artist_credits: true,
            observed_before: 0,
            artists: vec![Artist {
                rating_key: "artist".into(),
                title: "Artist".into(),
                ..Default::default()
            }],
            albums: vec![Album {
                rating_key: "album".into(),
                title: "Album".into(),
                parent_title: Some("Artist".into()),
                parent_rating_key: Some("artist".into()),
                ..Default::default()
            }],
            tracks,
            playlists: vec![],
            libraries: vec![],
            extensions: Default::default(),
        }
        .prepare();
        let timestamp =
            crate::library::cache::now() - crate::library::cache::REFRESH_INTERVAL.as_secs() - 1;
        // Simulate a snapshot written before guest-only visibility was indexed.
        let mut compact = serde_json::to_value(catalog.browse()).unwrap();
        compact["artists"]["compilations"]
            .as_object_mut()
            .unwrap()
            .remove("guest_only_keys");
        ticket.write_at(&compact, timestamp).unwrap();
        let hit = read_browse_catalog(&ticket, None).unwrap().unwrap();
        assert_eq!(hit.timestamp, timestamp);
        assert!(hit.stale);
        let restored = hit.value;
        assert_eq!(restored.catalog.artists.len(), 2);
        assert_eq!(restored.catalog.albums.len(), 1);
        assert_eq!(restored.catalog.tracks.len(), 500);
        assert!(restored.artists.compilations.guest_albums["track_artist:guest"].contains("album"));
        assert_eq!(restored.lookup.len, 0);
        let mut state = AppState::new();
        install(&mut state, restored);
        assert!(
            state
                .build_artist_root_items()
                .iter()
                .any(|item| item.key() == "artist")
        );
        assert!(
            !state
                .build_artist_root_items()
                .iter()
                .any(|item| item.key() == "track_artist:guest")
        );
        state.set_compilation_artists_visible(true);
        assert!(
            state
                .build_artist_root_items()
                .iter()
                .any(|item| item.key() == "track_artist:guest")
        );
        install(&mut state, catalog);
        assert_eq!(state.library.all_tracks.len(), 501);
    }

    #[test]
    fn compact_sole_folder_cache_is_usable_before_full_catalog_migration() {
        let dir = tempfile::tempdir().unwrap();
        let current = crate::library::cache::Store::at(dir.path().into(), ("nav", None::<String>))
            .unwrap()
            .ticket("browse-catalog-v1");
        let legacy = crate::library::cache::Store::at(dir.path().into(), ("nav", Some("1")))
            .unwrap()
            .ticket("browse-catalog-v1");
        let compact = Catalog {
            separate_artist_credits: true,
            observed_before: 0,
            artists: vec![],
            albums: vec![],
            tracks: vec![],
            playlists: vec![],
            libraries: vec![crate::navidrome::MusicFolder {
                id: "1".into(),
                name: "Music".into(),
            }],
            extensions: Default::default(),
        }
        .prepare()
        .browse();
        legacy.write_at(&compact, 123).unwrap();
        assert!(
            read_browse_catalog(&current, Some((legacy.clone(), "other".into())))
                .unwrap()
                .is_none()
        );
        let hit = read_browse_catalog(&current, Some((legacy, "1".into())))
            .unwrap()
            .unwrap();
        assert_eq!(hit.timestamp, 123);
        assert!(hit.stale);
        assert!(hit.value.catalog.tracks.is_empty());
        assert!(read_browse_catalog(&current, None).unwrap().is_none());
    }

    #[test]
    fn sole_folder_reuses_legacy_cache_but_never_a_multi_folder_catalog() {
        let dir = tempfile::tempdir().unwrap();
        let new = crate::library::cache::Store::at(dir.path().into(), ("nav", None::<String>))
            .unwrap()
            .ticket("catalog");
        let old = crate::library::cache::Store::at(dir.path().into(), ("nav", Some("1")))
            .unwrap()
            .ticket("catalog");
        let mut catalog = Catalog {
            separate_artist_credits: true,
            observed_before: 0,
            artists: vec![],
            albums: vec![],
            tracks: vec![],
            playlists: vec![],
            libraries: vec![crate::navidrome::MusicFolder {
                id: "1".into(),
                name: "Music Library".into(),
            }],
            extensions: Default::default(),
        };
        old.write(&catalog).unwrap();
        assert!(
            read_catalog(&new, Some((old.clone(), "other".into())))
                .unwrap()
                .is_none()
        );
        catalog.libraries.push(crate::navidrome::MusicFolder {
            id: "other".into(),

            name: "Other".into(),
        });
        old.write(&catalog).unwrap();
        assert!(
            read_catalog(&new, Some((old.clone(), "1".into())))
                .unwrap()
                .is_none()
        );
        catalog.libraries.pop();
        old.write_at(&catalog, 123).unwrap();
        let hit = read_catalog(&new, Some((old, "1".into())))
            .unwrap()
            .unwrap();
        assert!(hit.stale);
        assert_eq!(hit.timestamp, 123);
        let migrated = read_catalog(&new, None).unwrap().unwrap();
        assert!(migrated.stale);
        assert_eq!(migrated.timestamp, 123);
    }
}

#[cfg(test)]
mod startup_navigation_tests {
    use super::*;
    #[test]
    fn catalog_arrival_fills_an_aggregate_column_opened_during_startup() {
        let mut state = AppState::new();
        state.artist_nav = crate::app::state::BrowseNavigationState::with_root("artists", vec![]);
        state
            .artist_nav
            .columns
            .push(crate::app::state::BrowseColumn::new(
                "all albums",
                vec![crate::app::state::BrowseItem::AllTracks {
                    scope: crate::app::state::AllTracksScope::Library,
                    thumb: None,
                }],
            ));
        let catalog = Catalog {
            separate_artist_credits: true,
            observed_before: 0,
            albums: vec![Album {
                rating_key: "album".into(),
                title: "Album".into(),
                ..Default::default()
            }],
            artists: vec![],
            tracks: vec![],
            playlists: vec![],
            libraries: vec![],
            extensions: Default::default(),
        };
        install(&mut state, catalog.prepare());
        assert!(
            state.artist_nav.columns[1]
                .items
                .iter()
                .any(|item| item.key() == "album")
        );
    }
}

/// Retain an early page until its catalog metadata has been published.
pub(crate) fn publish_preview(state: &mut AppState) -> Vec<Action> {
    if !state.library.artists_loading {
        if state.library.all_tracks.is_empty() {
            if let Some(tracks) = state.library.catalog_preview_tracks.take() {
                state.library.all_tracks = std::sync::Arc::new(tracks);
            }
        } else {
            state.library.catalog_preview_tracks = None;
        }
        return crate::app::catalog_loading::preview_ready(state)
            .into_iter()
            .collect();
    }
    vec![]
}

#[cfg(test)]
mod track_refresh_tests {
    use super::*;
    #[test]
    fn track_columns_share_catalog_rows_until_reordered() {
        use crate::app::state::{BrowseColumn, BrowseItem, ColumnSortMode};
        use std::sync::Arc;

        let catalog = Arc::new(vec![
            Track {
                title: "Beta".into(),
                rating_key: "b".into(),
                ..Default::default()
            },
            Track {
                title: "Alpha".into(),
                rating_key: "a".into(),
                ..Default::default()
            },
        ]);
        let mut column = BrowseColumn::new_with_tracks(
            "all tracks",
            BrowseItem::from_tracks(&catalog),
            catalog.clone(),
        );
        assert!(Arc::ptr_eq(&catalog, &column.tracks));

        column.apply_sort(ColumnSortMode::ByTitle);
        assert_eq!(column.tracks[0].rating_key, "a");
        assert_eq!(catalog[0].rating_key, "b");
        column.unshuffle();
        assert!(Arc::ptr_eq(&catalog, &column.tracks));
    }

    #[test]
    fn full_track_catalog_preserves_column_options_and_selected_identities() {
        use crate::app::state::{BrowseColumn, BrowseItem, ColumnSortMode, PlayAllRow};
        let track = |key: &str, title: &str| Track {
            rating_key: key.into(),
            title: title.into(),
            ..Default::default()
        };
        let tracks = vec![track("b", "Beta"), track("a", "Alpha")];
        let mut column =
            BrowseColumn::new_with_tracks("all tracks", BrowseItem::from_tracks(&tracks), tracks);
        column.apply_sort(ColumnSortMode::ByTitle);
        column.selected_index = 1;
        column.selected_set.insert(1);
        column.selection_anchor = Some(1);
        column.artwork_visible = true;
        column.play_all_row = Some(PlayAllRow::AllTracks {
            label: "All Tracks".into(),
        });
        let updated = vec![
            track("c", "Charlie"),
            track("b", "Beta"),
            track("a", "Alpha"),
        ];
        column.replace_content(BrowseItem::from_tracks(&updated), updated);
        assert_eq!(column.selected_item().unwrap().key(), "b");
        assert_eq!(
            column.items[*column.selected_set.first().unwrap()].key(),
            "b"
        );
        assert_eq!(column.items[column.selection_anchor.unwrap()].key(), "b");
        assert_eq!(column.sort_mode, ColumnSortMode::ByTitle);
        assert!(column.artwork_visible && column.play_all_row.is_some());
        assert_eq!(
            column
                .items
                .iter()
                .map(|item| item.key())
                .collect::<Vec<_>>(),
            ["a", "b", "c"]
        );
    }
}
