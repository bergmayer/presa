//! Navidrome source lifecycle. Catalog data has one owner: AppState.library.
pub(crate) mod album_artists;
pub mod album_notes;
use super::*;
use crate::navidrome::{Client, Source};
use crate::util::SecretString;

pub(super) mod catalog;
pub(super) mod playlists;
pub mod random_albums;
pub(crate) use catalog::reload_saved;
pub use catalog::{Catalog, check_staleness, load as reload, open};
pub mod commands;

pub(crate) mod effects;
mod mapping;
pub(super) mod observations;
pub mod playlist_edit;
pub(crate) mod radio;
pub(crate) mod recommendations;
pub(crate) mod remix;
pub use effects::media::prefetch_waveform;
pub use effects::{intercept, play, scrobble};

#[derive(Debug, Clone)]
pub struct Session {
    pub source: Source,
    pub client: Client,
    pub extensions: std::collections::HashSet<String>,
}
#[derive(Debug)]
struct IncompleteAlbumTracks {
    expected: u32,
    received: usize,
}

impl std::fmt::Display for IncompleteAlbumTracks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Server returned an incomplete album track list (expected {}, received {})",
            self.expected, self.received
        )
    }
}

impl std::error::Error for IncompleteAlbumTracks {}

const PORTRAIT_PREFIX: &str = "artist-portrait:";

pub(crate) fn portrait_key(key: &str, name: &str) -> String {
    format!(
        "{PORTRAIT_PREFIX}{}:{}",
        urlencoding::encode(key),
        urlencoding::encode(name)
    )
}

impl Session {
    /// Read the shared artwork cache or download a bounded cover image.
    pub async fn artwork(&self, key: &str, library: &str) -> anyhow::Result<Vec<u8>> {
        effects::media::cover(self, key, library).await
    }

    pub fn cache_store(&self) -> anyhow::Result<crate::library::cache::Store> {
        super::manager::navidrome_store(&self.source, self.client.folder.clone())
    }
    pub fn key(&self, id: &str) -> String {
        format!("navidrome:{}:{}", self.source.id, urlencoding::encode(id))
    }
    pub fn id(&self, key: &str) -> anyhow::Result<String> {
        let prefix = format!("navidrome:{}:", self.source.id);
        let id = key
            .strip_prefix(&prefix)
            .ok_or_else(|| anyhow::anyhow!("Item belongs to a different account"))?;
        Ok(urlencoding::decode(id)?.into_owned())
    }

    /// Read ordered playlist contents from the shared persistent cache first.
    pub async fn playlist_tracks(&self, key: &str) -> anyhow::Result<Vec<Track>> {
        playlists::tracks(self, key, None).await
    }

    pub async fn album_tracks(&self, key: &str) -> anyhow::Result<Vec<Track>> {
        self.album_tracks_cached(key, self.cache_store()?).await
    }
    /// Resolve every member before publishing work, so a failed metadata read
    /// cannot turn a partial release into a successful album download.
    pub(crate) async fn release_tracks(
        &self,
        members: &[String],
        refresh_known_members: bool,
    ) -> anyhow::Result<Vec<Track>> {
        use futures::{StreamExt, TryStreamExt, stream};
        let single = !refresh_known_members && members.len() == 1;
        let parts: Vec<Vec<Track>> = stream::iter(0..members.len())
            .map(|index| {
                let member = &members[index];
                async move {
                    if refresh_known_members {
                        self.browse_album_tracks(member, true).await
                    } else if single {
                        self.album_tracks(member).await
                    } else {
                        self.fetch_album_tracks(member).await
                    }
                }
            })
            .buffered(4)
            .try_collect()
            .await?;
        let mut tracks: Vec<Track> = parts.into_iter().flatten().collect();
        if members.len() > 1 {
            crate::services::compilations::order_release_tracks(&mut tracks);
        }
        Ok(tracks)
    }

    async fn album_tracks_cached(
        &self,
        key: &str,
        store: crate::library::cache::Store,
    ) -> anyhow::Result<Vec<Track>> {
        let cached = self.cached_album_listing(&store, key).await;
        if let Some(hit) = cached
            && !hit.stale
            && !hit.value.is_empty()
        {
            return Ok(hit.value);
        }
        Ok(self.fetch_album_detail(key, store).await?.1)
    }

    async fn cached_album_listing(
        &self,
        store: &crate::library::cache::Store,
        key: &str,
    ) -> Option<crate::library::cache::Hit<Vec<Track>>> {
        let key = format!("album-tracks:{key}");
        self.cached_listing(store.ticket(&key), &key)
            .await
            .ok()
            .flatten()
    }

    /// Item IDs are account-wide. Reuse the newest legacy copy on an account-cache miss.
    async fn cached_listing<T>(
        &self,
        ticket: crate::library::cache::Ticket,
        key: &str,
    ) -> anyhow::Result<Option<crate::library::cache::Hit<T>>>
    where
        T: serde::de::DeserializeOwned + serde::Serialize + Send + 'static,
    {
        let source = self.source.clone();
        let key = key.to_owned();
        crate::app::tasks::spawn_blocking(move || {
            let ttl = crate::library::cache::REFRESH_INTERVAL;
            if let Some(hit) = ticket.read(ttl)? {
                return Ok(Some(hit));
            }
            let mut candidates: Vec<_> = source
                .libraries
                .iter()
                .filter_map(|folder| {
                    let old = super::manager::navidrome_store(&source, Some(folder.id.clone()))
                        .ok()?
                        .ticket(&key);
                    Some((old.stored_timestamp()?, old))
                })
                .collect();
            candidates.sort_by_key(|(time, _)| std::cmp::Reverse(*time));
            for (_, old) in candidates {
                if let Ok(Some(hit)) = old.read(ttl) {
                    if let Err(error) = ticket.write_at(&hit.value, hit.timestamp) {
                        tracing::warn!(%error, "Migrate cached Navidrome listing");
                    }
                    return Ok(Some(hit));
                }
            }
            Ok(None)
        })
        .await?
    }
    pub async fn fetch_album_tracks(&self, key: &str) -> anyhow::Result<Vec<Track>> {
        self.fetch_album_tracks_to(key, self.cache_store()?).await
    }
    async fn fetch_album_tracks_to(
        &self,
        key: &str,
        store: crate::library::cache::Store,
    ) -> anyhow::Result<Vec<Track>> {
        Ok(self.fetch_album_detail(key, store).await?.1)
    }

    async fn browse_album_tracks(
        &self,
        key: &str,
        known_member: bool,
    ) -> anyhow::Result<Vec<Track>> {
        let store = self.cache_store()?;
        let observation = observations::Request::new(&store);
        let (album, tracks) = self.fetch_album_detail(key, store).await?;
        observation.detail(album, &tracks, known_member).await;
        Ok(tracks)
    }

    async fn fetch_album_detail(
        &self,
        key: &str,
        store: crate::library::cache::Store,
    ) -> anyhow::Result<(crate::library::models::Album, Vec<Track>)> {
        let ticket = store.ticket(&format!("album-tracks:{key}"));
        let id = self.id(key)?;
        let (mut album, listing) = self.client.album_detail(&id).await?;
        anyhow::ensure!(album.id == id, "Server returned a different album");
        anyhow::ensure!(
            album.song_count.is_some()
                || matches!(listing, crate::navidrome::AlbumListing::Supplied),
            "Navidrome did not supply an album track list or count"
        );
        if let Some(expected) = album.song_count.filter(|&count| count > 0)
            && album.song.len() < expected as usize
        {
            // Confirm a short listing against this album ID when the count disagrees.
            let search = self
                .client
                .song_pages(&album.name, |songs| {
                    songs
                        .into_iter()
                        .filter(|song| song.album_id.as_deref() == Some(id.as_str()))
                        .collect()
                })
                .await;
            let listed = std::mem::take(&mut album.song);
            album.song = search.unwrap_or_default();
            let confirmed_short = !listed.is_empty() && album.song.len() == listed.len() && {
                let ids: std::collections::HashSet<_> =
                    listed.iter().map(|song| &song.id).collect();
                ids.len() == listed.len() && album.song.iter().all(|song| ids.contains(&song.id))
            };
            let expected = if confirmed_short {
                listed.len() as u32
            } else {
                expected
            };
            if album.song.len() != expected as usize
                && let Ok(response) = self
                    .client
                    .call("getMusicDirectory", &[("id", id.clone())])
                    .await
                && response["directory"]["id"].as_str() == Some(id.as_str())
                && let Some(children) = response["directory"]["child"].as_array()
            {
                let songs = children
                    .iter()
                    .filter(|child| {
                        child["isDir"] != true && child["albumId"].as_str() == Some(id.as_str())
                    })
                    .map(|child| serde_json::from_value(child.clone()))
                    .collect::<Result<Vec<_>, _>>();
                if let Ok(songs) = songs
                    && songs.len() == expected as usize
                {
                    album.song = songs;
                }
            }
            if album.song.len() != expected as usize {
                if let Some(hit) = self.cached_album_listing(&store, key).await
                    && hit.value.len() == expected as usize
                    && hit
                        .value
                        .iter()
                        .all(|track| track.parent_rating_key.as_deref() == Some(key))
                {
                    return Ok((self.album(album), hit.value));
                }
                return Err(IncompleteAlbumTracks {
                    expected,
                    received: album.song.len(),
                }
                .into());
            }
        }
        let mut ids = std::collections::HashSet::new();
        anyhow::ensure!(
            album.song.iter().all(|song| song
                .album_id
                .as_deref()
                .is_none_or(|parent| parent == id)
                && !song.id.trim().is_empty()
                && ids.insert(&song.id)),
            "Server returned an inconsistent album track list"
        );

        album.song_count = Some(u32::try_from(album.song.len())?);
        album
            .song
            .sort_by(|a, b| a.album_order().cmp(&b.album_order()));
        let tracks: Vec<_> = std::mem::take(&mut album.song)
            .into_iter()
            .map(|mut song| {
                song.album_id.get_or_insert_with(|| id.clone());
                let mut track = self.track(song);
                if track.grandparent_title.is_none() {
                    track.grandparent_title = album.artist.clone().map(mapping::clean);
                }
                track
            })
            .collect();
        let cached = tracks.clone();
        match crate::app::tasks::spawn_blocking(move || ticket.write(&cached)).await {
            Ok(Ok(())) => {}
            Ok(Err(error)) => tracing::warn!(%error, "Album metadata cache write failed"),
            Err(error) => tracing::warn!(%error, "Album metadata cache worker failed"),
        }
        Ok((self.album(album), tracks))
    }

    /// Artist pages inferred from album or song credits can lack a current server ID.
    pub(crate) async fn artist_record(
        &self,
        key: &str,
        name: &str,
    ) -> anyhow::Result<Option<crate::navidrome::Artist>> {
        if let Ok(id) = self.id(key) {
            match self.client.artist(&id).await {
                Ok(artist) => {
                    anyhow::ensure!(artist.id == id, "Server returned a different artist");
                    return Ok(Some(artist));
                }
                Err(error) if crate::navidrome::item_unavailable(&error, "getArtist") => {}
                Err(error) => return Err(error),
            }
        }
        self.client.performer(name).await
    }

    pub async fn artist_tracks(&self, key: &str) -> anyhow::Result<Vec<Track>> {
        use futures::{StreamExt, TryStreamExt, stream};
        let artist = self.client.artist(&self.id(key)?).await?;
        let albums: Vec<Vec<Track>> = stream::iter(artist.album)
            .map(|album| async move { self.album_tracks(&self.key(&album.id)).await })
            .buffered(4)
            .try_collect()
            .await?;
        Ok(albums.into_iter().flatten().collect())
    }
}

#[derive(Debug, Clone)]
pub enum NavAction {
    FavoriteObserved {
        item: commands::FavoriteItem,
        starred: bool,
    },
    AlbumArtists {
        artist: String,
        document: crate::services::biography::Biography,
    },
    AlbumNotes {
        key: String,
        info: album_notes::AlbumInfo,
    },
    PlaylistEdited {
        playlist: crate::library::models::Playlist,
        tracks: Vec<Track>,
        selection: Option<(usize, Vec<usize>)>,
        conflict: bool,
    },
    WaveformPrefetched {
        key: String,
        result: Result<(), String>,
    },
    TrackPreview {
        generation: u64,
        request_id: u64,
        tracks: Vec<Track>,
    },
    BrowseCatalog {
        generation: u64,
        request_id: u64,
        catalog: catalog::PreparedCatalog,
    },
    ReconcileObservations,
    FinishArtistRefresh(String),
    RefreshArtist {
        key: String,
        name: String,
    },
    ObservedCatalog(catalog::PreparedMusic, std::collections::HashSet<String>),
    SearchReady {
        query: String,
        catalog_id: u64,
        results: crate::library::models::SearchResults,
    },
    RandomAlbumsLoaded {
        generation: u64,
        result: Result<Vec<crate::library::models::Album>, String>,
    },
    QueueEdit {
        expected: Vec<String>,
        action: Box<Action>,
    },
    Command(commands::Command),
    CollectionPreview {
        generation: u64,
        operation_id: u64,
        request_id: u64,
        kind: commands::CollectionKind,
        items: commands::Collection,
    },
    List {
        request_id: u64,
        kind: commands::CollectionKind,
        items: commands::Collection,
    },
    Text {
        request_id: u64,
        result: Result<String, String>,
    },
    RestoreQueue {
        request_id: u64,
        tracks: Vec<Track>,
        index: usize,
        position: u64,
    },
    Password {
        source: Source,
        password: SecretString,
        analysis: Option<super::dialogs::AnalysisSetup>,
    },
    Connected {
        generation: u64,
        result: Result<Session, String>,
        password: Option<SecretString>,
        analysis: Option<super::dialogs::AnalysisSetup>,
    },
    Rename {
        id: String,
        name: String,
    },
    Remove(String),
    ReloadSavedCatalog {
        generation: u64,
        request_id: u64,
    },
    Catalog {
        from_cache: bool,
        generation: u64,
        request_id: u64,
        refreshing: bool,
        timestamp: u64,
        result: Result<catalog::PreparedCatalog, String>,
    },
    /// Partial results owned by an active source operation.
    Progress {
        generation: u64,
        request_id: u64,
        slot: &'static str,
        actions: Vec<Action>,
    },
    Completed {
        generation: u64,
        request_id: u64,
        slot: &'static str,
        result: Result<Vec<Action>, String>,
    },
    Event(Box<Event>),
}
impl From<NavAction> for Action {
    fn from(action: NavAction) -> Self {
        SourceAction::Navidrome(Box::new(action)).into()
    }
}
impl From<SourceAction> for Action {
    fn from(action: SourceAction) -> Self {
        Self::Source(action)
    }
}

pub async fn choose(
    choice: LibraryChoice,
    state: &mut AppState,
    audio: &mut AudioPlayer,
    tx: &mpsc::Sender<Event>,
) -> anyhow::Result<Vec<Action>> {
    match choice {
        LibraryChoice::AddNavidrome => {
            state
                .popups
                .set_library_dialog(Some(super::dialogs::Dialog::Navidrome(
                    super::dialogs::ServerForm::new(None),
                )))
        }
        LibraryChoice::Navidrome { source } => {
            let reconnect = state.sources.reconnect_sources.remove(&source.id);
            if !reconnect
                && state
                    .sources
                    .active
                    .navidrome()
                    .is_some_and(|s| s.source.id == source.id)
            {
                state.popups.set_library_picker_active(false);
                return Ok(vec![]);
            }
            super::reset_source(state, audio, tx).await?;
            state.view = View::Browse;
            state.library_loading = true;
            state.popups.set_library_picker_active(false);
            let generation = state.connection_generation;
            let tx = tx.clone();
            let task = crate::app::tasks::spawn(async move {
                let result = async {
                    let id = source.id.clone();
                    let password = crate::app::tasks::spawn_blocking(move || {
                        crate::library::credentials::load_source("navidrome", &id)
                    })
                    .await??
                    .ok_or_else(|| {
                        anyhow::anyhow!(
                            "Password missing; open Libraries and use C to set credentials"
                        )
                    })?;
                    // Saved accounts can browse their cache without waiting for
                    // a server handshake. A new account still verifies sign-in.
                    Ok(Session {
                        client: Client::new(&source, SecretString::from(password.as_str()), None)?,
                        source,
                        extensions: Default::default(),
                    })
                }
                .await
                .map_err(|e: anyhow::Error| format!("{e:#}"));
                let _ = tx
                    .send(Event::Effect(
                        NavAction::Connected {
                            generation,
                            result,
                            password: None,
                            analysis: None,
                        }
                        .into(),
                    ))
                    .await;
            });
            state.sources.nav_connection_task = Some(TaskLease::new(&task));
        }
        _ => unreachable!(),
    }
    Ok(vec![])
}

async fn connect(mut source: Source, password: SecretString) -> anyhow::Result<Session> {
    source.url = crate::util::server_url::resolve(&source.url, "rest/ping").await?;
    let mut session = Session {
        client: Client::new(&source, password, None)?,
        source,
        extensions: Default::default(),
    };
    discover(&mut session).await?;
    Ok(session)
}

async fn discover(session: &mut Session) -> anyhow::Result<()> {
    let client = &session.client;
    let (ping, extensions) = tokio::join!(
        client.call("ping", &[]),
        client.call("getOpenSubsonicExtensions", &[])
    );
    if let Err(error) = ping {
        if crate::navidrome::interrupted_request(&error) {
            return Err(error.context(format!(
                "Could not reach {}. Check the server address, network, and any VPN it requires",
                client.host()
            )));
        }
        return Err(error);
    }
    session.extensions = match extensions {
        Ok(response) => response["openSubsonicExtensions"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v["name"].as_str().map(str::to_owned))
            .collect(),
        Err(error) => {
            tracing::warn!("Navidrome extension discovery: {error}");
            Default::default()
        }
    };
    Ok(())
}

pub async fn dispatch(
    action: NavAction,
    state: &mut AppState,

    audio: &mut AudioPlayer,
    config: &mut Config,
    tx: &mpsc::Sender<Event>,
) -> anyhow::Result<Vec<Action>> {
    match action {
        NavAction::FavoriteObserved { item, starred } => {
            if let Some((observed, value)) = state.sources.favorite_status.get_mut(item.slot())
                && *observed == item
            {
                *value = Some(starred);
            }
        }
        NavAction::RefreshArtist { key, name } => {
            observations::refresh_artist(state, tx, key, name);
        }
        NavAction::FinishArtistRefresh(status) => {
            observations::reconcile_with_status(state, tx, Some(status))
        }
        NavAction::ReconcileObservations => observations::reconcile(state, tx),
        NavAction::ObservedCatalog(catalog, removed) => {
            catalog::remove_obsolete_album_rows(state, &removed);
            catalog::install_music(state, catalog);
            crate::app::handlers::dispatch_search::warm_catalog(state, tx);
            if !state.search.query.trim().is_empty()
                && (state.popups.search_active() || state.view == View::Search)
            {
                return Ok(vec![
                    crate::app::action::SearchAction::ExecuteLocalSearch.into(),
                ]);
            }
        }
        NavAction::RandomAlbumsLoaded { generation, result } => {
            return Ok(random_albums::loaded(state, generation, result));
        }
        NavAction::PlaylistEdited {
            playlist,
            tracks,
            selection,
            conflict,
        } => {
            return Ok(playlist_edit::applied(
                state, playlist, tracks, selection, conflict,
            ));
        }
        NavAction::Command(command) => {
            let destination = match &command {
                commands::Command::Append { playlist, .. }
                    if !state.downloads.is_offline()
                        && state
                            .library
                            .playlists
                            .iter()
                            .any(|p| &p.rating_key == playlist && !p.smart) =>
                {
                    Some(playlist.clone())
                }
                _ => None,
            };
            commands::dispatch(command, state, tx);
            if let Some(key) = destination {
                return Ok(vec![
                    crate::app::action::SettingsAction::RememberPlaylistDestination(key).into(),
                ]);
            }
        }
        NavAction::CollectionPreview {
            generation,
            operation_id,
            request_id,
            kind,
            items,
        } => {
            if generation == state.library_generation
                && state
                    .sources
                    .nav_tasks
                    .get("collection")
                    .is_some_and(|(id, _)| *id == operation_id)
            {
                return Ok(vec![
                    NavAction::List {
                        request_id,
                        kind,
                        items,
                    }
                    .into(),
                ]);
            }
        }
        NavAction::List {
            request_id,
            kind,
            items,
        } => {
            if request_id != state.artist_nav_request_id
                || state.sources.nav_collection != Some(kind)
                || state.browse_category != BrowseCategory::Library
            {
                return Ok(vec![]);
            }
            state.artist_nav.focused_column = 0;
            let (items, tracks) = match items {
                commands::Collection::Albums(albums) => (
                    crate::app::state::BrowseItem::from_albums(
                        &albums,
                        &state.library.album_display_artist,
                    ),
                    vec![],
                ),
                commands::Collection::Artists(artists) => (
                    crate::app::state::BrowseItem::from_artists(&artists),
                    vec![],
                ),
                commands::Collection::Tracks(tracks) => {
                    (crate::app::state::BrowseItem::from_tracks(&tracks), tracks)
                }
            };
            let initial = state
                .artist_nav
                .columns
                .first()
                .is_none_or(|column| column.items.is_empty());
            if state.artist_nav.columns.is_empty() {
                state
                    .artist_nav
                    .columns
                    .push(crate::app::state::BrowseColumn::new(kind.label(), vec![]));
            }
            use crate::app::state::{ColumnSortMode, SortColumnType};
            let column = &mut state.artist_nav.columns[0];
            let date_sort = match kind {
                commands::CollectionKind::RecentlyAdded => {
                    column.date_added_order =
                        Some(items.iter().map(|item| item.key().to_owned()).collect());
                    Some((SortColumnType::RecentAlbums, ColumnSortMode::ByDateAdded))
                }
                commands::CollectionKind::RecentlyPlayed => {
                    column.last_played_order =
                        Some(items.iter().map(|item| item.key().to_owned()).collect());
                    Some((SortColumnType::PlayedAlbums, ColumnSortMode::ByLastPlayed))
                }
                _ => None,
            };
            if initial && let Some((kind, default_mode)) = date_sort {
                let preference = config
                    .ui
                    .dated_album_sorts
                    .get(kind.preference_key())
                    .filter(|preference| kind.available_modes().contains(&preference.mode));
                column.sort_mode = preference.map_or(default_mode, |preference| preference.mode);
                column.sort_ascending = preference.is_some_and(|preference| preference.ascending);
            }
            column.replace_content(items, tracks);
            if initial {
                let mut column = state.artist_nav.columns.remove(0);
                state.initialize_column_artwork(&mut column);
                state.artist_nav.columns.insert(0, column);
            }
            state.artist_nav.loading = false;
            return Ok(crate::app::filtering::refresh_column(state, 0)
                .into_iter()
                .collect());
        }
        NavAction::Text { request_id, result } => {
            if let Some(popup) = state
                .popups
                .text_mut()
                .filter(|p| p.request_id == request_id)
            {
                popup.text = result.unwrap_or_else(|e| e);
            }
        }
        NavAction::RestoreQueue {
            request_id,
            tracks,
            index,
            position,
        } => {
            if request_id != state.queue_play_request_id {
                return Ok(vec![]);
            }
            crate::app::queue_edit::record(state, "Restore saved queue");
            audio.stop();
            state.sources.media = crate::app::sources::MediaPreparation::Idle;
            state.queue.tracks = tracks;
            state.queue.index = (!state.queue.tracks.is_empty())
                .then_some(index.min(state.queue.tracks.len().saturating_sub(1)));
            state.queue.shuffle = crate::app::state::QueueShuffle::Original;
            state.queue_play_request_id = state.queue_play_request_id.wrapping_add(1);
            state.radio.clear();
            state.set_playback_mode(super::super::state::PlaybackMode::Queue);
            state.playback.status = PlayStatus::Stopped;
            state.playback.position_ms = position;
            state.playback.duration_ms = state.current_track().map_or(0, Track::duration_ms);
            state.show_library_playback(Some(View::Queue));
            helpers::play_current_track(tx, state, audio);
            state.set_status("Queue restored".into());
            return Ok(vec![PlaybackAction::Seek(position).into()]);
        }
        NavAction::Event(event) => {
            return Ok(crate::app::dispatch::handle_core_event(*event, state, tx));
        }
        NavAction::QueueEdit { expected, action } => {
            if state
                .playback_tracks()
                .iter()
                .map(|track| &track.rating_key)
                .eq(expected.iter())
            {
                return Ok(vec![*action]);
            }
            state.set_status("Queue changed; remix discarded".into());
        }
        NavAction::Password {
            source,
            password,
            analysis,
        } => {
            if config
                .navidrome_sources
                .iter()
                .any(|saved| saved.id != source.id && saved.same_account(&source))
            {
                state.set_error("That Navidrome account is already added".into());
                return Ok(vec![]);
            }
            state.advance_connection_generation();
            // Credentials are validated before replacing the saved account. Current playback
            // remains usable while this request runs.
            let generation = state.connection_generation;
            let tx = tx.clone();
            let saved_id = config
                .navidrome_sources
                .iter()
                .find(|s| s.id == source.id && s.same_account(&source))
                .map(|s| s.id.clone());
            let task = crate::app::tasks::spawn(async move {
                let result: anyhow::Result<_> = async {
                    let music = async {
                        let password = if password.is_empty() {
                            if let Some(id) = saved_id {
                                crate::app::tasks::spawn_blocking(move || {
                                    crate::library::credentials::load_source("navidrome", &id)
                                })
                                .await??
                                .map(|value| SecretString::from(value.as_str()))
                                .unwrap_or_default()
                            } else {
                                password
                            }
                        } else {
                            password
                        };
                        let session = connect(source, password.clone()).await?;
                        Ok::<_, anyhow::Error>((session, password))
                    };
                    let analysis = async {
                        match analysis {
                            Some(setup) => super::audiomuse::verify_setup(setup).await.map(Some),
                            None => Ok(None),
                        }
                    };
                    let ((session, password), analysis) = tokio::try_join!(music, analysis)?;
                    Ok((session, password, analysis))
                }
                .await;
                let (result, password, analysis) = match result {
                    Ok((session, password, analysis)) => (Ok(session), Some(password), analysis),
                    Err(e) => (Err(format!("{e:#}")), None, None),
                };
                let _ = tx
                    .send(Event::Effect(
                        NavAction::Connected {
                            generation,
                            result,
                            password,
                            analysis,
                        }
                        .into(),
                    ))
                    .await;
            });
            state.sources.nav_connection_task = Some(TaskLease::new(&task));
            if let Some(super::dialogs::Dialog::Navidrome(form)) = state.popups.library_dialog_mut()
            {
                form.busy = true;
                form.error = None;
            }
            state.set_status("Connecting to Navidrome…".into());
        }
        NavAction::WaveformPrefetched { key, result } => {
            if matches!(&state.sources.next_waveform, NextWaveform::Loading(pending) if pending == &key)
            {
                state.sources.next_waveform = match result {
                    Ok(()) => NextWaveform::Ready(key),
                    Err(error) => {
                        tracing::debug!(%error, "Next waveform unavailable");
                        NextWaveform::Failed(key)
                    }
                };
            }
        }
        NavAction::Connected {
            generation,
            result,
            password,
            analysis,
        } => {
            if generation != state.connection_generation {
                return Ok(vec![]);
            }
            state.sources.nav_connection_task = None;
            state.library_loading = false;
            let session = match result {
                Ok(s) => s,
                Err(e) => {
                    if let Some(super::dialogs::Dialog::Navidrome(form)) =
                        state.popups.library_dialog_mut()
                    {
                        form.busy = false;
                        form.error = Some(e);
                        return Ok(vec![]);
                    }
                    state.set_error(e);
                    state
                        .popups
                        .set_library_picker_active(!super::manager::settings_active(state));
                    return Ok(vec![]);
                }
            };
            if config
                .navidrome_sources
                .iter()
                .any(|saved| saved.id != session.source.id && saved.same_account(&session.source))
            {
                state.set_error("That Navidrome account is already added".into());
                return Ok(vec![]);
            }
            if password.is_some() || analysis.is_some() {
                let id = session.source.id.clone();
                let analysis = analysis.map(|setup| (session.source.analysis_key(None), setup));
                // Save both checked connections before changing config. If the
                // second credential write fails, restore the first account's secret.
                let saved = crate::app::tasks::spawn_blocking(move || -> anyhow::Result<_> {
                    let changed_music = password.is_some();
                    let previous = if changed_music {
                        crate::library::credentials::load_source("navidrome", &id)?
                    } else { None };
                    if let Some(password) = password {
                        crate::library::credentials::save_source("navidrome", &id, password)?;
                    }
                    if let Some((key, setup)) = analysis {
                        if let Err(error) = crate::library::credentials::save_source("audiomuse", &key, setup.password) {
                            if changed_music {
                                let old = previous.as_deref().map(|value| SecretString::from(value.as_str())).unwrap_or_default();
                                crate::library::credentials::save_source("navidrome", &id, old)
                                    .map_err(|restore| anyhow::anyhow!("Save AudioMuse credentials: {error}; restore music-server credentials: {restore}"))?;
                            }
                            return Err(error);
                        }
                        return Ok(Some((key, setup.connection)));
                    }
                    Ok(None)
                }).await?;
                match saved {
                    Ok(Some((key, connection))) => {
                        config
                            .audiomuse_connections
                            .insert(key.clone(), connection.clone());
                        state.sources.audiomuse.connections.insert(key, connection);
                    }
                    Ok(None) => {}
                    Err(error) => {
                        if let Some(super::dialogs::Dialog::Navidrome(form)) =
                            state.popups.library_dialog_mut()
                        {
                            form.busy = false;
                            form.error = Some(format!("Save credentials: {error}"));
                        } else {
                            state.set_error(format!("Save credentials: {error}"));
                        }
                        return Ok(vec![]);
                    }
                }
            }
            // Checking a setup form saves the account. Choosing a library is a
            // separate action, so another source and its playback stay active.
            if matches!(
                state.popups.library_dialog(),
                Some(super::dialogs::Dialog::Navidrome(_))
            ) {
                let id = session.source.id.clone();
                config.navidrome_sources.retain(|s| s.id != id);
                let choice = LibraryChoice::Navidrome {
                    source: session.source.clone(),
                };
                config.navidrome_sources.push(session.source);
                state.sources.navidrome = config.navidrome_sources.clone();
                state.sources.reconnect_sources.insert(id.clone());
                state.popups.set_library_dialog(None);
                super::manager::reset_selection(state);
                state.popups.library_picker_index = super::choices(state)
                    .iter()
                    .position(
                        |c| matches!(c, LibraryChoice::Navidrome { source, .. } if source.id == id),
                    )
                    .unwrap_or(0);
                dispatch_settings::save_config_in_background(
                    tx,
                    config,
                    "save Navidrome connection",
                );
                super::cache::start(choice, false, state, tx);
                state.set_status("Connection saved. Scanning library in the background.".into());
                return Ok(vec![]);
            }
            state.popups.set_library_dialog(None);
            super::reset_source(state, audio, tx).await?;
            config
                .navidrome_sources
                .retain(|s| s.id != session.source.id);
            config.navidrome_sources.push(session.source.clone());
            state.sources.navidrome = config.navidrome_sources.clone();
            config.default_folder_source = None;
            config.default_navidrome = Some(crate::navidrome::Selection {
                source_id: session.source.id.clone(),
                folder: session.client.folder.clone(),
            });
            state.active_library = Some(format!(
                "navidrome:{}:{}",
                session.source.id,
                session.client.folder.as_deref().unwrap_or("all")
            ));
            state.sources.active = ActiveSource::Navidrome(Box::new(session));
            super::restore_library_artwork(state, config);
            state.sources.sonic_disabled_libraries = config.sonic_disabled_libraries.clone(); // Request slots own server health and retries.
            state.view = View::Browse;
            state.browse_category = BrowseCategory::Library;
            state.category_column_index = state.row_index_for_category(BrowseCategory::Library);
            state.category_column_focused = false;
            dispatch_settings::save_config_in_background(tx, config, "save Navidrome account");
            catalog::open(state, tx);
        }
        NavAction::Rename { id, name } => {
            if !name.trim().is_empty() {
                if let Some(source) = config.navidrome_sources.iter_mut().find(|s| s.id == id) {
                    source.name = name.trim().into();
                }
                state.sources.navidrome = config.navidrome_sources.clone();
                dispatch_settings::save_config_in_background(
                    tx,
                    config,
                    "rename Navidrome account",
                );
            }
        }
        NavAction::Remove(id) => {
            for choice in super::library_choices(state)
                .into_iter()
                .filter(|c| matches!(c, LibraryChoice::Navidrome {source,..} if source.id == id))
            {
                super::cache::cancel(&choice, state);
            }
            let managing = super::manager::settings_active(state);
            let credential_id = id.clone();
            let analysis_keys: Vec<_> = config
                .audiomuse_connections
                .keys()
                .filter(|key| {
                    serde_json::from_str::<serde_json::Value>(key)
                        .ok()
                        .is_some_and(|value| value[1].as_str() == Some(id.as_str()))
                })
                .cloned()
                .collect();
            let credentials_to_remove = analysis_keys.clone();
            match crate::app::tasks::spawn_blocking(move || {
                for key in credentials_to_remove {
                    crate::library::credentials::save_source(
                        "audiomuse",
                        &key,
                        SecretString::default(),
                    )?;
                }
                crate::library::credentials::save_source(
                    "navidrome",
                    &credential_id,
                    SecretString::default(),
                )
            })
            .await?
            {
                Ok(()) => {}
                Err(e) => {
                    state.set_error(format!("Remove account: {e}"));
                    return Ok(vec![]);
                }
            }
            if state
                .sources
                .active
                .navidrome()
                .is_some_and(|s| s.source.id == id)
            {
                super::reset_source(state, audio, tx).await?;
                state.view = if managing {
                    View::Settings
                } else {
                    View::Browse
                };
                state.popups.set_library_picker_active(!managing);
            }
            config.navidrome_sources.retain(|s| s.id != id);
            config
                .ui
                .library_view_settings
                .retain(|key, _| !key.starts_with(&format!("navidrome:{id}:")));
            config.description_history.retain(|key, _| {
                serde_json::from_str::<serde_json::Value>(key)
                    .ok()
                    .is_none_or(|value| value[1].as_str() != Some(id.as_str()))
            });
            state.sources.audiomuse.description_history = config.description_history.clone();
            for key in analysis_keys {
                config.audiomuse_connections.remove(&key);
                state.sources.audiomuse.connections.remove(&key);
            }
            if config
                .default_navidrome
                .as_ref()
                .is_some_and(|selection| selection.source_id == id)
            {
                config.default_navidrome = None;
            }
            state.sources.navidrome = config.navidrome_sources.clone();
            dispatch_settings::save_config_in_background(tx, config, "remove Navidrome account");
        }
        NavAction::ReloadSavedCatalog {
            generation,
            request_id,
        } => {
            if generation == state.library_generation && request_id == state.sources.list_id {
                catalog::reload_saved(state, tx);
            }
        }
        NavAction::Catalog {
            from_cache,
            generation,
            request_id,
            refreshing,
            timestamp,
            result,
        } => {
            if generation != state.library_generation || request_id != state.sources.list_id {
                return Ok(vec![]);
            }
            if !refreshing {
                state.sources.listing = None;
            }
            state.library_loading = refreshing;
            state.library.artists_loading = false;
            state.library.playlists_loading = false;
            match result {
                Ok(catalog) => {
                    state
                        .cache_mgmt
                        .category_timestamps
                        .insert(super::super::state::RefreshCategory::Artists, timestamp);
                    if !refreshing {
                        state
                            .cache_mgmt
                            .failures
                            .remove(&super::super::state::RefreshCategory::Artists);
                        if from_cache
                            && crate::library::cache::refresh_due(
                                timestamp,
                                crate::library::cache::now(),
                            )
                        {
                            catalog::schedule_retry(state);
                        }
                    }
                    let pending = crate::app::catalog_loading::complete(state);
                    catalog::install(state, catalog);
                    observations::reconcile(state, tx);
                    if !refreshing {
                        super::cache::warm_catalog(state, tx);
                        crate::app::handlers::dispatch_search::warm_catalog(state, tx);
                    }
                    let mut follow_ups: Vec<Action> = pending.into_iter().collect();
                    follow_ups.extend(crate::app::filtering::refresh_column(
                        state,
                        state.list_filter.column,
                    ));
                    if !refreshing
                        && !from_cache
                        && let Some(library_key) = state.active_library.clone().filter(|key| {
                            config
                                .ui
                                .library_view_settings
                                .get(key)
                                .is_some_and(|view| !view.playlists.is_empty())
                                || state
                                    .playlist_views
                                    .get(key)
                                    .is_some_and(|views| !views.is_empty())
                        })
                    {
                        follow_ups.push(
                            crate::app::action::SettingsAction::PrunePlaylistViews {
                                library_key,
                                live_playlist_keys: state
                                    .library
                                    .playlists
                                    .iter()
                                    .map(|p| p.rating_key.clone())
                                    .collect(),
                            }
                            .into(),
                        );
                    }
                    if !state.search.query.trim().is_empty()
                        && (state.popups.search_active() || state.view == View::Search)
                    {
                        follow_ups
                            .push(crate::app::action::SearchAction::ExecuteLocalSearch.into());
                    }
                    super::sonic::reconcile(state);
                    // A cold start (or cache clear) may finish the catalog after
                    // the user has already opened an analysis view. Resume that
                    // selection instead of leaving an empty, inert pane.
                    if state.artist_nav.loading
                        && state.sources.audiomuse.snapshot.is_none()
                        && !state
                            .sources
                            .nav_tasks
                            .contains_key(super::audiomuse::SYNC_SLOT)
                        && let Some(commands::CollectionKind::AudioMuse(feature)) = state.sources.nav_collection.filter(|kind| matches!(kind, commands::CollectionKind::AudioMuse(f) if !f.is_search())) {
                            follow_ups.push(super::audiomuse::Command::Open { feature, refresh: false }.into());
                            return Ok(follow_ups);
                        }
                    if !refreshing {
                        super::audiomuse::check_staleness(state, tx);
                    }
                    return Ok(follow_ups);
                }
                Err(error) => {
                    crate::app::catalog_loading::failed(state);
                    observations::reconcile(state, tx);
                    if matches!(
                        state.sources.nav_collection,
                        Some(commands::CollectionKind::AudioMuse(_))
                    ) && !state
                        .sources
                        .nav_tasks
                        .contains_key(super::audiomuse::SYNC_SLOT)
                    {
                        state.artist_nav.loading = false;
                    }
                    catalog::schedule_retry(state);
                    tracing::error!(%error, "Navidrome catalog load failed");
                    let message = if matches!(
                        state.library.catalog_loading,
                        crate::app::catalog_loading::State::Ready
                    ) {
                        format!("Navidrome refresh failed. Showing your saved library. {error}")
                    } else {
                        format!(
                            "Could not load Navidrome: {error}. Existing library data is unchanged."
                        )
                    };
                    state.set_recoverable_error(
                        message,
                        super::super::state::NotificationTarget::RefreshLibrary,
                    );
                }
            }
        }
        NavAction::TrackPreview {
            generation,
            request_id,
            tracks,
        } => {
            if generation == state.library_generation
                && request_id == state.sources.list_id
                && matches!(
                    state.library.catalog_loading,
                    crate::app::catalog_loading::State::Browsing { .. }
                )
            {
                let previous = state.library.all_tracks.clone();
                state.library.catalog_preview_tracks = Some(tracks);
                let actions = catalog::publish_preview(state);
                if !std::sync::Arc::ptr_eq(&previous, &state.library.all_tracks) {
                    observations::reconcile(state, tx);
                }
                return Ok(actions);
            }
        }
        NavAction::BrowseCatalog {
            generation,
            request_id,
            catalog,
        } => {
            if generation == state.library_generation && request_id == state.sources.list_id {
                catalog::install(state, catalog);
                crate::app::handlers::dispatch_search::warm_catalog(state, tx);
                state.library.artists_loading = false;
                state.library.playlists_loading = false;
                let mut actions = catalog::publish_preview(state);
                observations::reconcile(state, tx);
                actions.extend(crate::app::filtering::refresh_column(
                    state,
                    state.list_filter.column,
                ));
                if !state.search.query.trim().is_empty()
                    && (state.popups.search_active() || state.view == View::Search)
                {
                    actions.push(crate::app::action::SearchAction::ExecuteLocalSearch.into());
                }
                return Ok(actions);
            }
        }
        NavAction::SearchReady {
            query,
            catalog_id,
            results,
        } => {
            if state.search.query == query && state.sources.list_id == catalog_id {
                state.search.results = Some(results);
            }
        }
        NavAction::AlbumArtists {
            artist,
            mut document,
        } => {
            album_artists::filter_recommendations(&state.library, &mut document);
            for item in document
                .related_artists
                .iter_mut()
                .filter(|a| a.thumb.is_none())
            {
                item.thumb = state
                    .library
                    .artists
                    .iter()
                    .chain(&state.library.track_artists)
                    .find(|a| a.rating_key == item.rating_key)
                    .and_then(|a| a.thumb.clone());
            }
            if let Some(related) = state.sources.album_artists.as_mut()
                && related.generation == state.library_generation
                && related.artist == artist
            {
                related.document = Some(document.clone());
                crate::app::handlers::helpers::biography::publish(state, &artist, document);
            }
        }
        NavAction::AlbumNotes { key, info } => {
            if let Some(notes) = state.sources.album_notes.as_mut()
                && notes.matches(state.library_generation, &key)
            {
                notes.info = info;
            }
        }
        NavAction::Progress {
            generation,
            request_id,
            slot,
            actions,
        } => {
            if generation == state.library_generation
                && state
                    .sources
                    .nav_tasks
                    .get(slot)
                    .is_some_and(|(id, _)| *id == request_id)
            {
                return Ok(actions);
            }
        }
        NavAction::Completed {
            generation,
            request_id,
            slot,
            result,
        } => {
            if generation != state.library_generation
                || state
                    .sources
                    .nav_tasks
                    .get(slot)
                    .is_none_or(|(id, _)| *id != request_id)
            {
                return Ok(vec![]);
            }
            state.sources.nav_tasks.remove(slot);
            if slot == crate::app::handlers::dispatch_search::SEARCH_DEBOUNCE_SLOT
                && !state.popups.search_active()
                && state.view != View::Search
            {
                return Ok(vec![]);
            }
            if slot == "search-index" {
                if let Err(error) = result {
                    tracing::warn!(%error, "Prepare catalog search");
                }
                return Ok(
                    if !state.search.query.is_empty()
                        && (state.popups.search_active() || state.view == View::Search)
                    {
                        vec![crate::app::action::SearchAction::ExecuteLocalSearch.into()]
                    } else {
                        vec![]
                    },
                );
            }
            if slot == "art-grid"
                && let Some(session) = state.sources.active.navidrome().cloned()
            {
                effects::media::art_batch(state, tx, &session, vec![]);
            }
            if slot == super::audiomuse::SYNC_SLOT {
                state.sources.audiomuse.refresh_failed = result.is_err();
            }
            if matches!(slot, "collection" | "audiomuse") {
                state.artist_nav.loading = false;
            }
            if slot == super::audiomuse::SYNC_SLOT
                && matches!(state.sources.nav_collection, Some(commands::CollectionKind::AudioMuse(f)) if !f.is_search())
            {
                state.artist_nav.loading = false;
            }
            match result {
                Ok(actions) => return Ok(actions),
                // Index maintenance must never interrupt browsing or playback,
                // including the first import before a complete cache exists.
                Err(error) if slot == super::audiomuse::SYNC_SLOT => {
                    crate::util::activity_error(&format!("AudioMuse refresh: {error}"));
                    if !super::audiomuse::viewing_analysis(state) {
                        return Ok(vec![]);
                    }
                    let retained = state
                        .sources
                        .audiomuse
                        .snapshot
                        .as_ref()
                        .filter(|s| !s.tracks.is_empty())
                        .map(|s| {
                            if s.updated == 0 {
                                "partial results kept"
                            } else {
                                "cached data kept"
                            }
                        });
                    state.set_status(match retained {
                        Some(retained) => format!("Couldn’t refresh AudioMuse · {retained}. Choose Refresh Library in an analysis category to retry."),
                        None => "Couldn’t refresh AudioMuse. Choose Refresh Library in an analysis category to retry.".into(),
                    });
                }
                Err(error) => state.set_error(error),
            }
        }
    }
    Ok(vec![])
}

#[cfg(test)]
mod async_discovery_tests {
    use super::*;
    use serde_json::json;
    use std::{sync::Arc, time::Duration};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[cfg(feature = "mobile")]
    #[tokio::test]
    async fn favorite_recovers_while_the_same_album_stays_open() {
        use crate::app::state::{BrowseColumn, PlayAllRow};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let source = Source {
            id: "favorite-fixture".into(),
            name: "Fixture".into(),
            url: format!("http://{}", listener.local_addr().unwrap()),
            username: "fixture".into(),
            libraries: vec![],
        };
        let server = tokio::spawn(async move {
            for status in ["503 Service Unavailable", "200 OK"] {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut request = [0; 4096];
                let count = socket.read(&mut request).await.unwrap();
                assert!(
                    std::str::from_utf8(&request[..count])
                        .unwrap()
                        .starts_with("GET /rest/getAlbum?")
                );
                let body = r#"{"subsonic-response":{"status":"ok","album":{"id":"album","name":"Album","starred":"2026-01-01"}}}"#;
                let reply = format!(
                    "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                );
                socket.write_all(reply.as_bytes()).await.unwrap();
            }
        });
        let session = Session {
            client: Client::new(&source, "fixture".into(), None).unwrap(),
            source,
            extensions: Default::default(),
        };
        let key = session.key("album");
        let mut column = BrowseColumn::new("Album", vec![]);
        column.play_all_row = Some(PlayAllRow::Album {
            rating_key: key.clone(),
            title: "Album".into(),
        });
        let mut state = AppState::new();
        state.view = View::Browse;
        state.artist_nav.columns = vec![column];
        state.sources.active = ActiveSource::Navidrome(Box::new(session));
        let (tx, mut rx) = mpsc::channel(8);
        commands::reconcile_favorite(&mut state, &tx);
        let item = commands::FavoriteItem::Album(key);
        assert_eq!(commands::favorite_status(&state, &item), None);
        let Some(Event::Effect(completion)) =
            tokio::time::timeout(Duration::from_secs(10), rx.recv())
                .await
                .unwrap()
        else {
            panic!("expected a favorite lookup completion");
        };
        crate::app::dispatch::dispatch_action(
            completion,
            &mut state,
            &mut AudioPlayer::new_without_audio(),
            &mut Config::default(),
            &tx,
        )
        .await
        .unwrap();
        assert_eq!(commands::favorite_status(&state, &item), Some(true));
        assert!(!state.sources.nav_tasks.contains_key(item.slot()));
        server.await.unwrap();
    }

    /// Answer one album per request. `until_requested` members are held back
    /// until that many requests arrived, so a caller that reads them one at a
    /// time never gets an answer. `failed` names the only member the server rejects.
    async fn release_server(
        until_requested: usize,
        failed: &str,
    ) -> (Source, tokio::task::JoinHandle<()>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let source = Source {
            id: "release-fixture".into(),
            name: "Fixture".into(),
            url: format!("http://{}", listener.local_addr().unwrap()),
            username: "fixture".into(),
            libraries: vec![],
        };
        let held = Arc::new(tokio::sync::Barrier::new(until_requested));
        let failed = failed.to_owned();
        let server = tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let held = held.clone();
                let failed = failed.clone();
                tokio::spawn(async move {
                    let mut request = [0; 4096];
                    let count = socket.read(&mut request).await.unwrap();
                    let text = std::str::from_utf8(&request[..count]).unwrap();
                    let id = text
                        .split("&id=")
                        .nth(1)
                        .unwrap()
                        .split_whitespace()
                        .next()
                        .unwrap()
                        .to_owned();
                    held.wait().await;
                    let body = if id == failed {
                        r#"{"subsonic-response":{"status":"failed","error":{"code":70}}}"#
                            .to_owned()
                    } else {
                        // Member "a" is disc 1, "b" disc 2 and "c" disc 3.
                        let disc = id.bytes().next().unwrap() - b'a' + 1;
                        format!(
                            r#"{{"subsonic-response":{{"status":"ok","album":{{"id":"{id}","name":"{id}","songCount":1,"song":[{{"id":"{id}-1","title":"Track","albumId":"{id}","discNumber":{disc}}}]}}}}}}"#
                        )
                    };
                    let reply = format!(
                        "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                        body.len()
                    );
                    socket.write_all(reply.as_bytes()).await.unwrap();
                });
            }
        });
        (source, server)
    }

    #[tokio::test]
    async fn release_members_are_read_concurrently_and_ordered_by_disc() {
        let (source, server) = release_server(3, "").await;
        let session = Session {
            client: Client::new(&source, "fixture".into(), None).unwrap(),
            source,
            extensions: Default::default(),
        };
        let members: Vec<String> = ["c", "a", "b"].map(|id| session.key(id)).into();
        let tracks = tokio::time::timeout(
            Duration::from_secs(10),
            session.release_tracks(&members, false),
        )
        .await
        .expect("release members are requested concurrently")
        .unwrap();
        let keys: Vec<String> = tracks.iter().map(|t| t.rating_key.clone()).collect();
        assert_eq!(
            keys,
            ["a-1", "b-1", "c-1"].map(|id| session.key(id)),
            "tracks follow release order whatever order the members arrive in"
        );
        server.abort();
    }

    #[tokio::test]
    async fn a_rejected_release_member_fails_the_whole_release() {
        let (source, server) = release_server(1, "b").await;
        let session = Session {
            client: Client::new(&source, "fixture".into(), None).unwrap(),
            source,
            extensions: Default::default(),
        };
        let members: Vec<String> = ["a", "b", "c"].map(|id| session.key(id)).into();
        let tracks = session.release_tracks(&members, false).await;
        let error = tracks.expect_err("a partial release is never published");
        assert!(
            error.to_string().contains("no longer available"),
            "the rejected member is the reason: {error:#}"
        );
        server.abort();
    }

    #[tokio::test]
    async fn account_reads_overlap_and_optional_extension_errors_still_allow_browsing() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let source = Source {
            id: "concurrency-fixture".into(),
            name: "Fixture".into(),
            url: format!("http://{}", listener.local_addr().unwrap()),
            username: "fixture".into(),
            libraries: vec![],
        };
        let barrier = Arc::new(tokio::sync::Barrier::new(2));
        let server = tokio::spawn(async move {
            let mut replies = tokio::task::JoinSet::new();
            for _ in 0..2 {
                let (mut socket, _) = listener.accept().await.unwrap();
                let barrier = barrier.clone();
                replies.spawn(async move {
                    let mut request = Vec::new();
                    let mut chunk = [0; 4096];
                    while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                        let n = socket.read(&mut chunk).await.unwrap();
                        assert!(n > 0);
                        request.extend_from_slice(&chunk[..n]);
                    }
                    let request = String::from_utf8(request).unwrap();
                    let payload = if request.contains("/getOpenSubsonicExtensions?") {
                        json!({"status":"failed", "error":{"code":70,"message":"Unsupported"}})
                    } else {
                        assert!(request.contains("/ping?"));
                        json!({"status":"ok"})
                    };
                    // No response is available until all account reads arrive.
                    barrier.wait().await;
                    let body = json!({"subsonic-response":payload}).to_string();
                    socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
                });
            }
            while let Some(reply) = replies.join_next().await {
                reply.unwrap();
            }
        });
        let mut session = Session {
            client: Client::new(&source, SecretString::from("fixture-password"), None).unwrap(),
            source,
            extensions: Default::default(),
        };
        let result = tokio::time::timeout(Duration::from_secs(5), discover(&mut session)).await;
        if result.is_err() {
            server.abort();
        }
        result
            .expect("account reads must run concurrently")
            .unwrap();
        assert!(session.source.libraries.is_empty());
        assert!(session.client.folder.is_none());
        assert!(session.extensions.is_empty());
        server.await.unwrap();
    }
}

#[cfg(test)]
mod visited_album_cache_tests {
    use super::*;
    #[tokio::test]
    async fn clearing_metadata_during_an_album_request_prevents_its_late_cache_write() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let dir = tempfile::tempdir().unwrap();
        let store =
            crate::library::cache::Store::at(dir.path().into(), "album-invalidation").unwrap();
        let invalidated = store.clone();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let source = Source {
            id: "fixture".into(),
            name: "Fixture".into(),
            url: format!("http://{}", listener.local_addr().unwrap()),
            username: "fixture".into(),
            libraries: vec![],
        };
        let session = Session {
            client: Client::new(&source, "fixture-password".into(), None).unwrap(),
            source,
            extensions: Default::default(),
        };
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = [0; 4096];
            assert!(socket.read(&mut request).await.unwrap() > 0);
            invalidated.clear().unwrap();
            let body = r#"{"subsonic-response":{"status":"ok","album":{"id":"album","name":"Album","song":[{"id":"track","title":"Track"}]}}}"#;
            socket
                .write_all(
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )
                    .as_bytes(),
                )
                .await
                .unwrap();
        });
        let key = session.key("album");
        let tracks = session
            .fetch_album_tracks_to(&key, store.clone())
            .await
            .unwrap();
        assert_eq!(tracks.len(), 1);
        server.await.unwrap();
        assert!(
            store
                .ticket(&format!("album-tracks:{key}"))
                .read::<Vec<Track>>(crate::library::cache::REFRESH_INTERVAL)
                .unwrap()
                .is_none()
        );
    }

    #[tokio::test]
    async fn fresh_visited_album_metadata_opens_without_a_server() {
        let dir = tempfile::tempdir().unwrap();
        let store =
            crate::library::cache::Store::at(dir.path().to_path_buf(), "album-fixture").unwrap();
        let source = Source {
            id: "fixture".into(),
            name: "Fixture".into(),
            url: "http://127.0.0.1:9".into(),
            username: "fixture".into(),
            libraries: vec![],
        };
        let session = Session {
            client: Client::new(&source, "fixture-password".into(), None).unwrap(),
            source,
            extensions: Default::default(),
        };
        let key = session.key("album");
        store
            .ticket(&format!("album-tracks:{key}"))
            .write(&vec![Track {
                rating_key: session.key("track"),
                title: "Cached track".into(),
                ..Default::default()
            }])
            .unwrap();
        let tracks = session.album_tracks_cached(&key, store).await.unwrap();
        assert_eq!(tracks[0].title, "Cached track");
    }
}
