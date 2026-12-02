//! Scoped observations supplement the weekly snapshot until a later full scan.
use super::*;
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
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |last| {
            Some(clock.max(last + 1))
        })
        .expect("timestamp update always supplies a value");
    clock.max(previous + 1)
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Observations {
    albums: HashMap<String, (u64, Album)>,
    tracks: HashMap<String, (u64, Vec<Track>)>,
}

impl Observations {
    fn newer_than(&mut self, cutoff: u64) {
        self.albums.retain(|_, (time, _)| *time >= cutoff);
        self.tracks.retain(|_, (time, _)| *time >= cutoff);
    }

    fn merge(
        &self,
        artists: &[Artist],
        albums: &[Album],
        tracks: &Arc<Vec<Track>>,
    ) -> Option<catalog::PreparedMusic> {
        if self.albums.is_empty() && self.tracks.is_empty() {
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
        if updates.is_empty() && scoped_tracks.is_empty() {
            return None;
        }
        let mut artists = artists.to_vec();
        let mut owners: HashSet<_> = artists.iter().map(|a| a.rating_key.clone()).collect();
        let mut albums: Vec<_> = albums
            .iter()
            .filter(|a| !updates.contains_key(a.rating_key.as_str()))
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
        self.save(albums, None, true).await;
    }

    pub(super) async fn detail(self, album: Album, tracks: &[Track], known_member: bool) {
        let key = album.rating_key.clone();
        self.save(vec![album], Some((key, tracks.to_vec())), known_member)
            .await;
    }

    async fn save(
        self,
        albums: Vec<Album>,
        detail: Option<(String, Vec<Track>)>,
        known_member: bool,
    ) {
        let result = crate::app::tasks::spawn_blocking(move || {
            self.ticket
                .update("catalog-observations", |data: &mut Observations| {
                    if !known_member
                        && detail
                            .as_ref()
                            .is_none_or(|(key, _)| !data.albums.contains_key(key))
                    {
                        return false;
                    }
                    for album in albums {
                        let key = album.rating_key.clone();
                        if data
                            .albums
                            .get(&key)
                            .is_none_or(|(time, _)| *time <= self.stamp)
                        {
                            data.albums.insert(key, (self.stamp, album));
                        }
                    }
                    if let Some((key, tracks)) = detail
                        && data
                            .tracks
                            .get(&key)
                            .is_none_or(|(time, _)| *time <= self.stamp)
                    {
                        data.tracks.insert(key, (self.stamp, tracks));
                    }
                    true
                })
                .map(|_| ())
        })
        .await;
        if !matches!(result, Ok(Ok(()))) {
            tracing::warn!(?result, "Save catalog observations");
        }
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
                let count = data.albums.len() + data.tracks.len();
                data.newer_than(cutoff);
                count != data.albums.len() + data.tracks.len()
            })
    {
        tracing::warn!(%error, "Compact catalog observations");
    }
}

pub(super) fn reconcile(state: &mut AppState, tx: &mpsc::Sender<Event>) {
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
            Ok(data.merge(&artists, &albums, &tracks))
        })
        .await??;
        Ok(prepared
            .into_iter()
            .map(|catalog| NavAction::ObservedCatalog(catalog).into())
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
