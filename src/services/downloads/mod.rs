//! Explicit offline audio storage, independent of the evictable metadata and artwork caches.
use crate::library::models::Track;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::{Path, PathBuf},
};

/// A committed local copy, scoped to its source library.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Entry {
    pub library: String,
    pub library_name: String,
    pub track: Track,
    pub bytes: u64,
    pub artwork: bool,
}
/// Persistent index. File names are derived from source identities, never server paths.
#[derive(Clone, Debug)]
pub struct Store {
    pub root: PathBuf,
    entries: BTreeMap<String, Entry>,
    unavailable: BTreeMap<String, Entry>,
    track_ids: HashMap<String, BTreeSet<String>>,
}
impl Default for Store {
    fn default() -> Self {
        Self {
            root: crate::config::XdgPaths::new("presa")
                .data_dir
                .join("downloads"),
            entries: BTreeMap::new(),
            unavailable: BTreeMap::new(),
            track_ids: HashMap::new(),
        }
    }
}
impl Store {
    /// Read the last durable index. Missing audio is not advertised as downloaded.
    /// # Errors
    /// Returns corrupt-index and filesystem errors without replacing the index.
    pub fn load(root: PathBuf) -> anyhow::Result<Self> {
        if !root.is_dir() {
            return Self::read_index(root, None);
        }
        let _lock = Self::lock(&root)?;
        let mut store = Self::read_index(root, None)?;
        store.reclaim_orphans()?;
        Ok(store)
    }

    fn reclaim_orphans(&mut self) -> anyhow::Result<()> {
        for directory in std::fs::read_dir(&self.root)? {
            let directory = directory?;
            let name = directory.file_name();
            let Some(id) = name.to_str() else { continue };
            if !valid_id(id)
                || self.entries.contains_key(id)
                || self.unavailable.contains_key(id)
                || !directory.file_type()?.is_dir()
            {
                continue;
            }
            let path = directory.path();
            let marker = path.join(".textamp-download");
            if std::fs::symlink_metadata(&marker)
                .is_ok_and(|meta| meta.is_file() && meta.len() == id.len() as u64)
                && std::fs::read_to_string(marker).is_ok_and(|value| value == id)
            {
                std::fs::remove_dir_all(path)?;
            }
        }
        Ok(())
    }

    fn read_index(root: PathBuf, previous: Option<&Self>) -> anyhow::Result<Self> {
        let path = root.join("index.json");
        let entries: BTreeMap<String, Entry> = match std::fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes)?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
            Err(error) => return Err(error.into()),
        };
        let mut store = Self {
            root,
            entries: BTreeMap::new(),
            unavailable: BTreeMap::new(),
            track_ids: HashMap::new(),
        };
        for (id, entry) in entries {
            if !valid_id(&id) {
                continue;
            }
            if previous
                .and_then(|old| old.entries.get(&id))
                .is_some_and(|old| old.bytes == entry.bytes)
                || store
                    .root
                    .join(&id)
                    .join("audio")
                    .metadata()
                    .is_ok_and(|m| m.is_file() && m.len() == entry.bytes && entry.bytes > 0)
            {
                store.insert_entry(id, entry);
            } else {
                store.unavailable.insert(id, entry);
            }
        }
        Ok(store)
    }
    /// Stable source-and-track key; identical provider IDs in different libraries stay separate.
    pub fn id(library: &str, track: &Track) -> String {
        format!(
            "{:x}",
            md5::compute(format!("{library}\0{}", track.rating_key))
        )
    }
    /// Local path for one indexed audio item.
    pub fn audio(&self, id: &str) -> Option<PathBuf> {
        self.entries
            .contains_key(id)
            .then(|| self.root.join(id).join("audio"))
    }
    /// Find a saved copy by immutable source origin.
    pub fn find(&self, track: &Track) -> Option<(&str, &Entry)> {
        self.track_ids
            .get(&track.rating_key)?
            .iter()
            .find_map(|id| {
                let entry = self.entries.get(id)?;
                (entry.track.origin == track.origin).then_some((id.as_str(), entry))
            })
    }

    pub fn entries(&self) -> &BTreeMap<String, Entry> {
        &self.entries
    }

    pub fn insert_entry(&mut self, id: String, entry: Entry) {
        self.remove_entry(&id);
        self.track_ids
            .entry(entry.track.rating_key.clone())
            .or_default()
            .insert(id.clone());
        self.entries.insert(id, entry);
    }

    pub fn remove_entry(&mut self, id: &str) -> Option<Entry> {
        self.unavailable.remove(id);
        let entry = self.entries.remove(id)?;
        let key = &entry.track.rating_key;
        if let Some(ids) = self.track_ids.get_mut(key) {
            ids.remove(id);
            if ids.is_empty() {
                self.track_ids.remove(key);
            }
        }
        Some(entry)
    }

    /// Commit an index after its audio has been durably installed.
    /// # Errors
    /// Returns serialization, write, or atomic replacement errors.
    fn save(&self) -> anyhow::Result<()> {
        std::fs::create_dir_all(&self.root)?;
        let mut file = tempfile::NamedTempFile::new_in(&self.root)?;
        if self.unavailable.is_empty() {
            serde_json::to_writer(&mut file, &self.entries)?;
        } else {
            serde_json::to_writer(
                &mut file,
                &self
                    .entries
                    .iter()
                    .chain(&self.unavailable)
                    .collect::<BTreeMap<_, _>>(),
            )?;
        }
        file.as_file().sync_all()?;
        file.persist(self.root.join("index.json"))?;
        Ok(())
    }
    fn lock(root: &Path) -> anyhow::Result<std::fs::File> {
        std::fs::create_dir_all(root)?;
        let lock = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(root.join("downloads.lock"))?;
        fs4::fs_std::FileExt::lock_exclusive(&lock)?;
        Ok(lock)
    }

    fn lock_current(&mut self) -> anyhow::Result<std::fs::File> {
        let lock = Self::lock(&self.root)?;
        *self = Self::read_index(self.root.clone(), Some(self))?;
        Ok(lock)
    }

    /// Delete audio before forgetting its index entry so interrupted removals can resume.
    fn delete_audio(&mut self, id: &str) -> anyhow::Result<()> {
        if self.entries.contains_key(id) || self.unavailable.contains_key(id) {
            match std::fs::remove_dir_all(self.root.join(id)) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
            self.remove_entry(id);
        }
        Ok(())
    }

    pub fn remove(&mut self, id: &str) -> anyhow::Result<()> {
        let _lock = self.lock_current()?;
        self.delete_audio(id)?;
        self.save()
    }

    pub fn remove_many(&mut self, ids: &[String]) -> anyhow::Result<()> {
        let _lock = self.lock_current()?;
        self.delete_entries(ids)
    }

    pub fn clear(&mut self) -> anyhow::Result<()> {
        let _lock = self.lock_current()?;
        self.reclaim_orphans()?;
        let ids = self
            .entries
            .keys()
            .chain(self.unavailable.keys())
            .cloned()
            .collect::<Vec<_>>();
        self.delete_entries(&ids)
    }

    fn delete_entries(&mut self, ids: &[String]) -> anyhow::Result<()> {
        let mut failure = None;
        for id in ids {
            if let Err(error) = self.delete_audio(id) {
                failure.get_or_insert(error);
            }
        }
        self.save()?;
        failure.map_or(Ok(()), Err)
    }
    /// Sum only committed audio bytes for download management.
    pub fn size(&self) -> u64 {
        self.entries.values().map(|entry| entry.bytes).sum()
    }
}
fn valid_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// Finish a temporary download in the store's filesystem with atomic replacement.
/// # Errors
/// Rejects incomplete files; an indexed copy is never overwritten.
pub fn install(
    store: &mut Store,
    id: String,
    entry: Entry,
    audio: &Path,
    artwork: Option<&[u8]>,
) -> anyhow::Result<()> {
    anyhow::ensure!(valid_id(&id) && entry.bytes > 0, "Invalid download");
    let _lock = store.lock_current()?;
    if store.entries.get(&id).is_some_and(|saved| {
        store
            .root
            .join(&id)
            .join("audio")
            .metadata()
            .is_ok_and(|m| m.len() == saved.bytes && saved.bytes > 0)
    }) {
        return Ok(());
    }
    anyhow::ensure!(
        std::fs::metadata(audio)?.len() == entry.bytes,
        "Incomplete download"
    );
    let staged = tempfile::Builder::new()
        .prefix(".download-")
        .tempdir_in(&store.root)?;
    std::fs::rename(audio, staged.path().join("audio"))?;
    if let Some(artwork) = artwork {
        std::fs::write(staged.path().join("artwork"), artwork)?;
    }
    let directory = store.root.join(&id);
    if directory.exists() {
        anyhow::ensure!(
            store.entries.contains_key(&id)
                || std::fs::read_to_string(directory.join(".textamp-download"))
                    .is_ok_and(|value| value == id),
            "Download destination is occupied"
        );
        std::fs::remove_dir_all(&directory)?;
    }
    std::fs::write(staged.path().join(".textamp-download"), &id)?;
    std::fs::rename(staged.path(), &directory)?;
    store.insert_entry(id.clone(), entry);
    if let Err(error) = store.save() {
        store.remove_entry(&id);
        let _ = std::fs::remove_dir_all(directory);
        return Err(error);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "manual row-command lookup measurement"]
    fn measure_download_lookups() {
        for count in [100, 5000] {
            let mut store = Store::default();
            for i in 0..count {
                let track = Track::from_folder("fixture", &format!("{i}.wav"));
                store.insert_entry(
                    Store::id("library", &track),
                    Entry {
                        track,
                        library: "library".into(),
                        library_name: "Fixture".into(),
                        artwork: false,
                        bytes: 1,
                    },
                );
            }
            let rows: Vec<_> = (0..100)
                .map(|i| Track::from_folder("fixture", &format!("{}.wav", i * count / 100)))
                .collect();
            let start = std::time::Instant::now();
            for track in &rows {
                assert!(std::hint::black_box(store.find(track)).is_some());
            }
            eprintln!("{count} downloads, 100 row commands: {:?}", start.elapsed());
        }
    }
    #[test]
    fn reopening_reclaims_only_marked_unindexed_downloads() {
        let root = tempfile::tempdir().unwrap();
        let owned = "a".repeat(32);
        let unrelated = root.path().join("b".repeat(32));
        let marked = root.path().join(&owned);
        for directory in [&marked, &unrelated] {
            std::fs::create_dir(directory).unwrap();
            std::fs::write(directory.join("audio"), b"test").unwrap();
        }
        std::fs::write(marked.join(".textamp-download"), owned).unwrap();
        Store::load(root.path().into()).unwrap();
        assert!(!marked.exists());
        assert!(unrelated.join("audio").is_file());
    }

    #[test]
    fn clearing_downloads_continues_after_one_copy_cannot_be_removed() {
        let directory = tempfile::tempdir().unwrap();
        let mut store = Store::load(directory.path().into()).unwrap();
        let ids = ["0".repeat(32), "1".repeat(32)];
        for id in &ids {
            store.insert_entry(
                id.clone(),
                Entry {
                    library: "fixture".into(),
                    library_name: "Fixture".into(),
                    track: Track::default(),
                    bytes: 1,
                    artwork: false,
                },
            );
        }
        let blocked = directory.path().join(&ids[0]);
        std::fs::write(&blocked, b"x").unwrap();
        let removable = directory.path().join(&ids[1]);
        std::fs::create_dir(&removable).unwrap();
        std::fs::write(removable.join("audio"), b"x").unwrap();

        store.save().unwrap();
        assert!(store.clear().is_err());
        assert!(!removable.exists());
        assert!(store.entries.contains_key(&ids[0]));
        std::fs::remove_file(blocked).unwrap();
        store.clear().unwrap();
        assert!(store.entries.is_empty());
        assert!(
            Store::load(directory.path().into())
                .unwrap()
                .entries
                .is_empty()
        );
    }

    #[test]
    fn source_ids_are_isolated_and_removed_audio_never_touches_originals() {
        let directory = tempfile::tempdir().unwrap();
        let original = directory.path().join("original.wav");
        std::fs::write(&original, b"audio").unwrap();
        let mut store = Store::load(directory.path().join("downloads")).unwrap();
        let track = Track {
            rating_key: "same".into(),
            ..Default::default()
        };
        let id = Store::id("one", &track);
        assert_ne!(id, Store::id("two", &track));
        std::fs::create_dir_all(&store.root).unwrap();
        let temporary = store.root.join("partial");
        std::fs::copy(&original, &temporary).unwrap();
        install(
            &mut store,
            id.clone(),
            Entry {
                library: "one".into(),
                library_name: "One".into(),
                track,
                bytes: 5,
                artwork: false,
            },
            &temporary,
            None,
        )
        .unwrap();
        assert_eq!(Store::load(store.root.clone()).unwrap().entries.len(), 1);
        store.remove(&id).unwrap();
        assert!(original.exists());
        assert!(store.entries.is_empty());
    }
    #[test]
    fn origin_index_rebuilds_from_disk_and_disambiguates_matching_track_keys() {
        let directory = tempfile::tempdir().unwrap();
        let mut store = Store::load(directory.path().into()).unwrap();
        let mut second = store.clone();
        let mut tracks = Vec::new();
        for library in ["one", "two"] {
            let mut track = Track::from_folder(library, "same.wav");
            track.rating_key = "same".into();
            let id = Store::id(library, &track);
            let part = directory.path().join("part");
            std::fs::write(&part, b"x").unwrap();
            install(
                if library == "one" {
                    &mut store
                } else {
                    &mut second
                },
                id.clone(),
                Entry {
                    library: library.into(),
                    library_name: library.into(),
                    track: track.clone(),
                    bytes: 1,
                    artwork: false,
                },
                &part,
                None,
            )
            .unwrap();
            assert_eq!(
                Store::load(directory.path().into())
                    .unwrap()
                    .find(&track)
                    .unwrap()
                    .0,
                id
            );
            tracks.push((track, id));
        }
        let mut store = Store::load(directory.path().into()).unwrap();
        for (track, id) in &tracks {
            assert_eq!(store.find(track).unwrap().0, id);
        }
        store.remove(&tracks[0].1).unwrap();
        assert!(store.find(&tracks[0].0).is_none());
        assert_eq!(store.find(&tracks[1].0).unwrap().0, tracks[1].1);
    }
    #[test]
    fn truncated_files_are_not_offered_as_downloads() {
        let root = tempfile::tempdir().unwrap();
        let mut store = Store::load(root.path().to_path_buf()).unwrap();
        let track = Track {
            rating_key: "x".into(),
            ..Default::default()
        };
        let id = Store::id("source", &track);
        store.insert_entry(
            id,
            Entry {
                library: "source".into(),
                library_name: "Source".into(),
                track,
                bytes: 12,
                artwork: false,
            },
        );
        store.save().unwrap();
        let mut reopened = Store::load(root.path().into()).unwrap();
        assert!(reopened.entries.is_empty());
        reopened.remove(&"f".repeat(32)).unwrap();
        assert!(reopened.entries.is_empty());
        assert_eq!(
            Store::load(root.path().into()).unwrap().unavailable.len(),
            1
        );
    }
}
