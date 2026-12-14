//! Scoped observations supplement the weekly snapshot until a later full scan.
use super::*;
use crate::app::action::SystemAction;
use crate::library::cache::{REFRESH_INTERVAL, Store};
use crate::library::models::{Album, Artist};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

const KEY: &str = "catalog-observations-v1";

pub(super) fn now() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static LAST: AtomicU64 = AtomicU64::new(0);
    let clock = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64;
    // macOS can return the same wall time for successive request starts.
    let previous = LAST
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |last| {
            Some(clock.max(last + 1))
        })
        .expect("timestamp update always supplies a value");
    clock.max(previous + 1)
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Observations {
    #[serde(default)]
    removed: HashMap<String, u64>,
    albums: HashMap<String, (u64, Album)>,
    tracks: HashMap<String, (u64, Vec<Track>)>,
}

impl Observations {
    fn newer_than(&mut self, cutoff: u64) {
        self.removed.retain(|_, stamp| *stamp >= cutoff);
        self.albums.retain(|_, (time, _)| *time >= cutoff);
        self.tracks.retain(|_, (time, _)| *time >= cutoff);
    }

    fn merge(
        &self,
        artists: &[Artist],
        albums: &[Album],
        tracks: &Arc<Vec<Track>>,
    ) -> Option<catalog::PreparedMusic> {
        if self.removed.is_empty() && self.albums.is_empty() && self.tracks.is_empty() {
            return None;
        }
        let mut updates: HashMap<_, _> = self
            .albums
            .iter()
            .map(|(key, (_, album))| (key.as_str(), album))
            .collect();
        for album in albums {
            if updates.get(album.rating_key.as_str()) == Some(&album) {
                updates.remove(album.rating_key.as_str());
            }
        }
        // A song may move between albums while the full catalog is cached.
        let mut newest_owner = HashMap::new();
        for (key, (stamp, rows)) in &self.tracks {
            for row in rows {
                let owner = (*stamp, key.as_str());
                let newest = newest_owner.entry(row.rating_key.as_str()).or_insert(owner);
                *newest = owner.max(*newest);
            }
        }
        let mut scoped_tracks: HashMap<_, Vec<_>> = self
            .tracks
            .iter()
            .map(|(key, (_, rows))| {
                let rows = rows
                    .iter()
                    .filter(|row| newest_owner[row.rating_key.as_str()].1 == key)
                    .collect();
                (key.as_str(), rows)
            })
            .collect();
        let mut old = HashMap::<&str, Vec<&Track>>::new();
        if !scoped_tracks.is_empty() {
            for track in tracks.iter() {
                if let Some(key) = track.parent_rating_key.as_deref()
                    && scoped_tracks.contains_key(key)
                {
                    old.entry(key).or_default().push(track);
                }
            }
            scoped_tracks.retain(|key, rows| !old.get(key).into_iter().flatten().eq(rows.iter()));
        }
        if updates.is_empty()
            && scoped_tracks.is_empty()
            && !albums
                .iter()
                .any(|album| self.removed.contains_key(&album.rating_key))
        {
            return None;
        }
        let mut artists = artists.to_vec();
        let mut owners: HashSet<_> = artists.iter().map(|a| a.rating_key.clone()).collect();
        let mut albums: Vec<_> = albums
            .iter()
            .filter(|a| {
                !updates.contains_key(a.rating_key.as_str())
                    && !self.removed.contains_key(&a.rating_key)
            })
            .cloned()
            .collect();
        for album in updates.into_values() {
            if let (Some(key), Some(name)) = (&album.parent_rating_key, &album.parent_title)
                && owners.insert(key.clone())
            {
                artists.push(Artist {
                    key: key.clone(),
                    rating_key: key.clone(),
                    title: name.clone(),
                    ..Default::default()
                });
            }
            albums.push(album.clone());
        }
        if scoped_tracks.is_empty() {
            return Some(catalog::PreparedMusic::new(
                artists,
                albums,
                tracks.clone(),
                vec![],
            ));
        }
        let replaced: HashSet<_> = scoped_tracks
            .values()
            .flat_map(|rows| rows.iter().map(|t| t.rating_key.as_str()))
            .collect();
        let mut tracks: Vec<_> = tracks
            .iter()
            .filter(|t| {
                !replaced.contains(t.rating_key.as_str())
                    && !t
                        .parent_rating_key
                        .as_deref()
                        .is_some_and(|key| scoped_tracks.contains_key(key))
            })
            .cloned()
            .collect();
        let mut batches: Vec<_> = scoped_tracks.into_iter().collect();
        batches.sort_unstable_by_key(|(key, _)| *key);
        let mut changed = Vec::with_capacity(batches.len());
        for (key, rows) in batches {
            changed.push(key.to_owned());
            tracks.extend(rows.into_iter().cloned());
        }
        Some(catalog::PreparedMusic::new(
            artists,
            albums,
            tracks.into(),
            changed,
        ))
    }
}

pub(super) struct Request {
    ticket: crate::library::cache::Ticket,
    stamp: u64,
}
impl Request {
    pub(super) fn new(store: &Store) -> Self {
        Self {
            ticket: store.ticket(KEY),
            stamp: now(),
        }
    }

    pub(super) async fn albums(self, albums: Vec<Album>) {
        if let Err(error) = self.save(albums, vec![], vec![], true).await {
            tracing::warn!(%error, "Save catalog observations");
        }
    }

    pub(super) async fn detail(self, album: Album, tracks: &[Track], known_member: bool) {
        let key = album.rating_key.clone();
        if let Err(error) = self
            .save(
                vec![album],
                vec![(key, tracks.to_vec())],
                vec![],
                known_member,
            )
            .await
        {
            tracing::warn!(%error, "Save catalog observations");
        }
    }

    async fn save(
        self,
        albums: Vec<Album>,
        details: Vec<(String, Vec<Track>)>,
        removed: Vec<String>,
        known_member: bool,
    ) -> anyhow::Result<()> {
        crate::app::tasks::spawn_blocking(move || {
            self.ticket
                .update("catalog-observations", |data: &mut Observations| {
                    if !known_member
                        && !details.iter().any(|(key, _)| data.albums.contains_key(key))
                    {
                        return false;
                    }
                    for key in removed {
                        if data.albums.get(&key).is_none_or(|(t, _)| *t <= self.stamp)
                            && data.tracks.get(&key).is_none_or(|(t, _)| *t <= self.stamp)
                        {
                            data.albums.remove(&key);
                            let last = data.removed.entry(key.clone()).or_default();
                            *last = (*last).max(self.stamp);
                            data.tracks.insert(key, (*last, vec![]));
                        }
                    }
                    for album in albums {
                        let key = album.rating_key.clone();
                        if data.removed.get(&key).is_some_and(|&t| t >= self.stamp) {
                            continue;
                        }
                        data.removed.remove(&key);
                        if data
                            .albums
                            .get(&key)
                            .is_none_or(|(time, _)| *time <= self.stamp)
                        {
                            data.albums.insert(key, (self.stamp, album));
                        }
                    }
                    for (key, tracks) in details {
                        if !data.removed.contains_key(&key)
                            && data
                                .tracks
                                .get(&key)
                                .is_none_or(|(time, _)| *time <= self.stamp)
                        {
                            data.tracks.insert(key, (self.stamp, tracks));
                        }
                    }
                    true
                })
                .map(|_| ())
        })
        .await?
    }
}
/// Called after a complete snapshot was persisted. Observations received during
/// that scan survive, including albums absent from its first page.
pub(crate) fn compact(store: &Store, cutoff: u64) {
    if !store.ticket(KEY).exists() {
        return;
    }
    if let Err(error) =
        store
            .ticket(KEY)
            .update("catalog-observations", |data: &mut Observations| {
                let count = data.albums.len() + data.tracks.len() + data.removed.len();
                data.newer_than(cutoff);
                count != data.albums.len() + data.tracks.len() + data.removed.len()
            })
    {
        tracing::warn!(%error, "Compact catalog observations");
    }
}

pub(super) fn refresh_artist(
    state: &mut AppState,
    tx: &mpsc::Sender<Event>,
    key: String,
    name: String,
) {
    use crate::services::artist_alias_service::normalize_artist_name;
    use futures::{StreamExt, TryStreamExt};
    let Some(session) = state.sources.active.navidrome().cloned() else {
        return;
    };
    if state.downloads.is_offline() {
        return;
    }
    let index = &state.library.compilations;
    let mut keys: HashSet<String> = state
        .library
        .albums
        .iter()
        .filter(|album| album.parent_rating_key.as_deref() == Some(&key))
        .map(|album| album.rating_key.clone())
        .collect();
    keys.extend(index.artist_map.get(&key).into_iter().flatten().cloned());
    keys.extend(index.guest_albums.get(&key).into_iter().flatten().cloned());
    keys.extend(
        index
            .single_artist
            .get(&key)
            .into_iter()
            .flatten()
            .map(|album| album.rating_key.clone()),
    );
    let members: Vec<_> = keys
        .iter()
        .flat_map(|key| index.album_keys(key).map(str::to_owned))
        .collect();
    keys.extend(members);
    state.set_status(format!("Refreshing {name} from server"));
    effects::spawn(state, tx, "artist-refresh", async move {
        let store = session.cache_store()?;
        let observation = Request::new(&store);
        let normalized = normalize_artist_name(&name);
        let song_matches = session.client.song_pages(&name, |songs| {
            songs
                .into_iter()
                .filter(|song| {
                    song.artist
                        .iter()
                        .chain(song.artists.iter().map(|credit| &credit.name))
                        .chain(song.album_artist.iter())
                        .chain(song.album_artists.iter().map(|credit| &credit.name))
                        .flat_map(|credit| credit.split(';'))
                        .any(|part| normalize_artist_name(part) == normalized)
                })
                .filter_map(|song| song.album_id)
                .collect()
        });
        let artist_metadata = async {
            if session.client.folder.is_none()
                && let Some(mut artist) = session.artist_record(&key, &name).await?
            {
                if session.id(&key).ok().as_ref() != Some(&artist.id) {
                    // A unique name lookup returns a summary; getArtist supplies its releases.
                    match session.client.artist(&artist.id).await {
                        Ok(full) if full.id == artist.id => artist = full,
                        Ok(_) => anyhow::bail!("Server returned a different artist"),
                        Err(error) if crate::navidrome::item_unavailable(&error, "getArtist") => {}
                        Err(error) => return Err(error),
                    }
                }
                Ok(Some(artist))
            } else {
                Ok(None)
            }
        };
        let (matches, artist) = tokio::try_join!(song_matches, artist_metadata)?;
        keys.extend(matches.iter().map(|id| session.key(id)));
        let mut portrait = None;
        if let Some(artist) = artist {
            portrait = artist
                .cover_art
                .map(|cover| (key.clone(), session.key(&cover)));
            keys.extend(artist.album.into_iter().map(|album| session.key(&album.id)));
        }
        enum Release {
            Current(Album, Vec<Track>),
            Removed(String),
            Incomplete,
        }
        let releases: Vec<_> = futures::stream::iter(keys.into_iter().map(|key| {
            let session = &session;
            let store = store.clone();
            async move {
                match session.fetch_album_detail(&key, store).await {
                    Ok((album, tracks)) => Ok(Release::Current(album, tracks)),
                    Err(error) if crate::navidrome::item_unavailable(&error, "getAlbum") => {
                        Ok(Release::Removed(key))
                    }
                    Err(error) if error.is::<IncompleteAlbumTracks>() => {
                        tracing::warn!(album_key = %key, %error, "Skipping incomplete album during artist refresh");
                        Ok(Release::Incomplete)
                    }
                    Err(error) => Err(error),
                }
            }
        }))
        .buffer_unordered(4)
        .try_collect()
        .await?;
        let mut albums = Vec::new();
        let mut details = Vec::new();
        let mut removed = Vec::new();
        let mut incomplete = 0;
        for release in releases {
            match release {
                Release::Current(album, tracks) => {
                    details.push((album.rating_key.clone(), tracks));
                    albums.push(album);
                }
                Release::Removed(key) => removed.push(key),
                Release::Incomplete => incomplete += 1,
            }
        }
        let mut status = format!("{name}: refreshed {} releases", albums.len());
        if !removed.is_empty() {
            status.push_str(&format!(", {} removed", removed.len()));
        }
        if incomplete > 0 {
            status.push_str(&format!(", {incomplete} incomplete"));
        }
        observation.save(albums, details, removed, true).await?;
        let mut actions = vec![NavAction::FinishArtistRefresh(status).into()];
        if let Some(portrait) = portrait {
            actions.push(SystemAction::LoadAlbumArt(vec![portrait]).into());
        }
        Ok(actions)
    });
}

pub(super) fn reconcile(state: &mut AppState, tx: &mpsc::Sender<Event>) {
    reconcile_with_status(state, tx, None);
}

pub(super) fn reconcile_with_status(
    state: &mut AppState,
    tx: &mpsc::Sender<Event>,
    status: Option<String>,
) {
    let Some(store) = state
        .sources
        .active
        .navidrome()
        .and_then(|s| s.cache_store().ok())
    else {
        return;
    };
    let artists = state.library.artists.clone();
    let albums = state.library.albums.clone();
    let tracks = state.library.all_tracks.clone();
    let cutoff = state.sources.catalog_observed_before;
    effects::spawn(state, tx, "catalog-observations", async move {
        // Rapid navigation can replace a request after its blocking work starts.
        // Keep one rebuild active and let superseded waiters cancel cheaply.
        static REBUILD: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
        let permit = REBUILD.acquire().await?;
        let prepared = crate::app::tasks::spawn_blocking(move || -> anyhow::Result<_> {
            let _permit = permit;
            let Some(hit) = store.ticket(KEY).read::<Observations>(REFRESH_INTERVAL)? else {
                return Ok(None);
            };
            let mut data = hit.value;
            data.newer_than(cutoff);
            Ok(data
                .merge(&artists, &albums, &tracks)
                .map(|music| (music, data.removed.into_keys().collect())))
        })
        .await??;
        Ok(prepared
            .into_iter()
            .map(|(catalog, removed)| NavAction::ObservedCatalog(catalog, removed).into())
            .chain(status.map(|message| SystemAction::SetStatus(message).into()))
            .collect())
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn album(key: &str, title: &str) -> Album {
        Album {
            rating_key: key.into(),
            title: title.into(),
            ..Default::default()
        }
    }
    fn track(key: &str) -> Track {
        Track {
            rating_key: key.into(),
            parent_rating_key: Some("album".into()),
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn removed_album_ignores_older_reads_and_accepts_a_later_return() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path().into(), "folder").unwrap();
        let old_detail = Request::new(&store);
        let removal = Request::new(&store);
        let removed_at = removal.stamp;
        removal
            .save(vec![], vec![], vec!["album".to_owned()], true)
            .await
            .unwrap();
        old_detail
            .detail(album("album", "Old"), &[track("old")], true)
            .await;
        let read = || {
            store
                .ticket(KEY)
                .read::<Observations>(REFRESH_INTERVAL)
                .unwrap()
                .unwrap()
                .value
        };
        assert_eq!(read().removed.get("album"), Some(&removed_at));
        assert!(!read().albums.contains_key("album"));
        let late_removal = Request::new(&store);
        Request::new(&store)
            .detail(album("album", "New"), &[track("new")], true)
            .await;
        late_removal
            .save(vec![], vec![], vec!["album".to_owned()], true)
            .await
            .unwrap();
        let data = read();
        assert!(data.removed.is_empty());
        assert_eq!(data.albums["album"].1.title, "New");
        assert_eq!(data.tracks["album"].1[0].rating_key, "new");
    }

    #[tokio::test]
    async fn overlapping_reads_keep_newer_metadata_and_respect_scope_and_clear() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path().into(), "folder").unwrap();
        let older = Request::new(&store);
        let newer = Request::new(&store);
        let scan_started = newer.stamp;
        newer.albums(vec![album("album", "New")]).await;
        older
            .albums(vec![album("album", "Old"), album("unchanged", "Other")])
            .await;
        Request::new(&store)
            .detail(album("outside", "Outside"), &[track("foreign")], false)
            .await;
        Request::new(&store)
            .detail(album("album", "New"), &[track("replacement")], false)
            .await;
        compact(&store, scan_started);
        let data = store
            .ticket(KEY)
            .read::<Observations>(REFRESH_INTERVAL)
            .unwrap()
            .unwrap()
            .value;
        assert_eq!(data.albums.len(), 1);
        assert_eq!(data.albums["album"].1.title, "New");
        assert!(!data.tracks.contains_key("outside"));
        let mut state = AppState::new();
        state.library.all_tracks = vec![track("removed")].into();
        let prepared = data.merge(&[], &[], &state.library.all_tracks).unwrap();
        catalog::install_music(&mut state, prepared);
        assert_eq!(state.library.all_tracks.len(), 1);
        assert_eq!(state.library.all_tracks[0].rating_key, "replacement");
        assert!(
            data.merge(
                &state.library.artists,
                &state.library.albums,
                &state.library.all_tracks
            )
            .is_none()
        );
        let pending = Request::new(&store);
        store.clear().unwrap();
        pending.albums(vec![album("late", "Cleared")]).await;
        assert!(!store.ticket(KEY).exists());
    }
}
