use super::*;
use crate::library::catalog::{Album, Artist, Playlist};
use crate::library::models::Genre;
use crate::library::track::Track;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Catalog {
    #[serde(default)]
    pub(crate) observed_before: u64,
    artists: Vec<Artist>,
    pub(crate) albums: Vec<Album>,
    tracks: Vec<Track>,
    pub(crate) playlists: Vec<Playlist>,
    libraries: Vec<crate::navidrome::MusicFolder>,
    extensions: std::collections::HashSet<String>,
}

/// Catalog and derived browsing data arrive together, under the same request guard.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct PreparedCatalog {
    #[serde(default)]
    explicit_artist_credits: bool,
    catalog: Catalog,
    artists: crate::services::compilations::ArtistIndex,
    lookup: crate::services::catalog_lookup::TrackLookup,
    #[serde(skip)]
    availability: crate::services::radio::Availability,
}

impl PreparedCatalog {
    fn browse(&self) -> Self {
        Self {
            explicit_artist_credits: self.explicit_artist_credits,
            catalog: Catalog {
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
        if let Err(error) = ticket.write_at(&self.browse(), timestamp) {
            tracing::warn!(%error, "Save browse catalog cache");
        }
    }
}

fn read_browse_catalog(
    ticket: &crate::library::cache::Ticket,
    legacy: Option<(crate::library::cache::Ticket, String)>,
) -> anyhow::Result<Option<crate::library::cache::Hit<PreparedCatalog>>> {
    let ttl = crate::library::cache::REFRESH_INTERVAL;
    if let Some(hit) = ticket
        .read::<PreparedCatalog>(ttl)?
        .filter(|hit| hit.value.explicit_artist_credits)
    {
        return Ok(Some(hit));
    }
    let Some((legacy, folder)) = legacy else {
        return Ok(None);
    };
    Ok(legacy.read::<PreparedCatalog>(ttl)?.filter(|hit| {
        hit.value.explicit_artist_credits
            && matches!(hit.value.catalog.libraries.as_slice(), [only] if only.id == folder)
    }))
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
    start(state, tx, true);
}
pub fn open(state: &mut AppState, tx: &mpsc::Sender<Event>) {
    let category = crate::app::state::RefreshCategory::Artists;
    if state.sources.listing.is_some()
        || state.cache_mgmt.failures.contains_key(&category)
        || state
            .cache_mgmt
            .category_timestamps
            .get(&category)
            .is_some_and(|timestamp| {
                !crate::library::cache::refresh_due(*timestamp, crate::library::cache::now())
            })
    {
        return;
    }
    start(state, tx, false);
}
pub fn check_staleness(state: &mut AppState, tx: &mpsc::Sender<Event>) {
    let category = super::super::super::state::RefreshCategory::Artists;
    if state.sources.listing.is_none()
        && !state.cache_mgmt.failures.contains_key(&category)
        && state
            .cache_mgmt
            .category_timestamps
            .get(&category)
            .is_none_or(|timestamp| {
                crate::library::cache::refresh_due(*timestamp, crate::library::cache::now())
            })
    {
        open(state, tx);
    }
}
fn start(state: &mut AppState, tx: &mpsc::Sender<Event>, force: bool) {
    state.track_pane_similar.retain(|_, result| result.is_ok());
    let Some(mut session) = state.sources.active.navidrome().cloned() else {
        return;
    };
    if state.notifications.error_target
        == Some(crate::app::state::NotificationTarget::RefreshLibrary)
    {
        state.clear_error();
    }
    let restore_browse = !matches!(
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
    let task = crate::app::tasks::spawn(async move {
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
                                crate::library::cache::Hit {
                                    value,
                                    stale: hit.stale,
                                    timestamp: hit.timestamp,
                                }
                            })
                    })
                })
                .await
                {
                    Ok(Ok(Some(hit))) => {
                        tracing::info!(
                            elapsed_ms = started.elapsed().as_millis(),
                            tracks = hit.value.catalog.tracks.len(),
                            stale = hit.stale,
                            "Navidrome full cache ready"
                        );
                        browse = None;
                        let refreshing = hit.stale;
                        if tx
                            .send(Event::Effect(
                                NavAction::Catalog {
                                    from_cache: true,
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
        let result = fetch(&mut session, browse).await;
        let timestamp = crate::library::cache::now();
        // Transfer the catalog to the worker and back instead of cloning a
        // potentially enormous library solely to serialize it.
        let result = match (ticket, result) {
            (ticket, Ok(catalog)) => {
                match crate::app::tasks::spawn_blocking(move || {
                    let prepared = catalog.prepare();
                    let saved = ticket
                        .map(|ticket| ticket.write_at(&prepared.catalog, timestamp))
                        .transpose();
                    if matches!(saved, Ok(Some(())))
                        && let Some(store) = observation_store
                    {
                        super::observations::compact(&store, prepared.catalog.observed_before);
                    }
                    prepared.save_browse(browse_ticket, timestamp);
                    (prepared, saved)
                })
                .await
                {
                    Ok((catalog, saved)) => {
                        if let Err(error) = saved {
                            tracing::warn!("Navidrome cache write: {error}");
                            let _ = tx
                                .send(Event::Effect(
                                    crate::app::action::SystemAction::ShowError(format!(
                                        "Save Navidrome cache: {error}"
                                    ))
                                    .into(),
                                ))
                                .await;
                        }
                        Ok(catalog)
                    }
                    Err(error) => Err(format!("Cache worker failed: {error}")),
                }
            }
            (_, Err(error)) => Err(error),
        };
        tracing::info!(
            elapsed_ms = started.elapsed().as_millis(),
            success = result.is_ok(),
            "Navidrome catalog load finished"
        );
        let _ = tx
            .send(Event::Effect(
                NavAction::Catalog {
                    from_cache: false,
                    generation,
                    request_id,
                    refreshing: false,
                    timestamp,
                    result,
                }
                .into(),
            ))
            .await;
    });
    state.sources.listing = Some(TaskLease::new(&task));
}

/// The active catalog request may publish browsing metadata before all tracks arrive.
pub(crate) struct BrowseRequest {
    generation: u64,
    request_id: u64,
    events: mpsc::Sender<Event>,
}

/// Fetch a complete catalog while optionally making its browsing roots available early.
pub(crate) async fn fetch(
    session: &mut Session,
    browse: Option<BrowseRequest>,
) -> Result<Catalog, String> {
    let observed_before = super::observations::now();
    let started = std::time::Instant::now();
    // Individual requests have deadlines and pagination has a finite page limit.
    // A large catalog may keep making progress for longer than five minutes.
    async {
        super::discover(session).await?;
        let mut preview_request = browse.as_ref().map(|request| {
            (
                request.generation,
                request.request_id,
                request.events.clone(),
            )
        });
        let track_session = session.clone();
        let metadata = async {
            let (artists, albums, playlists) = tokio::try_join!(
                session.client.artists(),
                session.client.albums("alphabeticalByName", &[]),
                fetch_playlists(session)
            )?;
            tracing::info!(
                elapsed_ms = started.elapsed().as_millis(),
                artists = artists.len(),
                albums = albums.len(),
                "Navidrome browse metadata fetched"
            );
            let catalog = Catalog {
                observed_before,
                artists: artists.into_iter().map(|a| session.artist(a)).collect(),
                albums: albums.into_iter().map(|a| session.album(a)).collect(),
                tracks: vec![],
                playlists,
                libraries: session.source.libraries.clone(),
                extensions: session.extensions.clone(),
            };
            if let Some(browse) = browse {
                let (catalog, preview) = crate::app::tasks::spawn_blocking(move || {
                    let prepared = catalog.prepare();
                    let preview = prepared.browse();
                    (prepared.catalog, preview)
                })
                .await?;
                // Partial track data never replaces the persistent complete catalog.
                let _ = browse
                    .events
                    .send(Event::Effect(
                        NavAction::BrowseCatalog {
                            generation: browse.generation,
                            request_id: browse.request_id,
                            catalog: preview,
                        }
                        .into(),
                    ))
                    .await;
                Ok::<_, anyhow::Error>(catalog)
            } else {
                Ok(catalog)
            }
        };
        let (mut catalog, mut tracks) = tokio::try_join!(
            metadata,
            session.client.song_pages("", move |page| {
                let tracks: Vec<_> = page
                    .into_iter()
                    .map(|song| track_session.track(song))
                    .collect();
                if let Some((generation, request_id, events)) = preview_request.take() {
                    let _ = events.try_send(Event::Effect(
                        NavAction::TrackPreview {
                            generation,
                            request_id,
                            tracks: tracks.clone(),
                        }
                        .into(),
                    ));
                }
                tracks
            })
        )?;
        tracing::info!(
            elapsed_ms = started.elapsed().as_millis(),
            tracks = tracks.len(),
            "Navidrome track catalog fetched"
        );
        let playlist_ticket = session
            .cache_store()
            .ok()
            .map(|s| s.ticket("playlist-list"));
        let catalog = crate::app::tasks::spawn_blocking(move || {
            tracks.sort_by(|a, b| {
                a.parent_rating_key
                    .cmp(&b.parent_rating_key)
                    .then_with(|| {
                        a.parent_index
                            .unwrap_or(1)
                            .cmp(&b.parent_index.unwrap_or(1))
                    })
                    .then_with(|| a.index.unwrap_or(0).cmp(&b.index.unwrap_or(0)))
                    .then_with(|| a.title.cmp(&b.title))
            });
            restore_playlists(playlist_ticket.as_ref(), &mut catalog.playlists);
            catalog.tracks = tracks;
            catalog
        })
        .await?;
        Ok(catalog)
    }
    .await
    .map_err(|e: anyhow::Error| format!("{e:#}"))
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
        let (artists, lookup) = index_music(&mut self.artists, &mut self.albums, &self.tracks);
        self.playlists
            .sort_by_cached_key(|a| helpers::sort_key(&a.title));
        PreparedCatalog {
            explicit_artist_credits: true,
            availability: crate::services::radio::Availability::build(&self.tracks, &self.albums),
            lookup,
            catalog: self,
            artists,
        }
    }

    pub(crate) fn track_ids(&self, session: &Session) -> std::collections::HashSet<String> {
        self.tracks
            .iter()
            .filter_map(|track| session.id(&track.rating_key).ok())
            .collect()
    }
}

pub fn install(state: &mut AppState, prepared: PreparedCatalog) {
    let PreparedCatalog {
        explicit_artist_credits: _,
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
        catalog.save_browse(Some(ticket.clone()), timestamp);
        let hit = ticket
            .read::<PreparedCatalog>(crate::library::cache::REFRESH_INTERVAL)
            .unwrap()
            .unwrap();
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
