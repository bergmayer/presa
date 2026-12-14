//! Library-scoped disk cache shared by whole-track analyses.
use serde::{Serialize, de::DeserializeOwned};
use std::{
    collections::hash_map::DefaultHasher,
    fs,
    hash::{Hash, Hasher},
    io::{BufWriter, Write},
    marker::PhantomData,
    path::PathBuf,
};

const MAX_RECORD: u64 = 32 * 1024 * 1024;
const MAX_TOTAL: u64 = 512 * 1024 * 1024;
static USAGE: std::sync::Mutex<Option<std::collections::HashMap<PathBuf, u64>>> =
    std::sync::Mutex::new(None);
pub trait AnalysisRecord: Serialize + DeserializeOwned {
    fn key(&self) -> &str;
    fn valid(&self) -> bool;
}

#[derive(Clone)]
pub struct AnalysisCache<T> {
    directory: PathBuf,
    record: PhantomData<T>,
}

impl<T: AnalysisRecord> AnalysisCache<T> {
    pub fn new(directory: PathBuf) -> Self {
        Self {
            directory,
            record: PhantomData,
        }
    }

    fn path(&self, scope: &str, key: &str) -> PathBuf {
        let mut hash = DefaultHasher::new();
        scope.hash(&mut hash);
        key.hash(&mut hash);
        self.directory.join(format!("{:016x}.json", hash.finish()))
    }

    pub fn load_scoped(&self, scope: &str, key: &str) -> Option<T> {
        let path = self.path(scope, key);
        if path.metadata().ok()?.len() > MAX_RECORD {
            return None;
        }
        let bytes = fs::read(path).ok()?;
        let data: T = serde_json::from_slice(&bytes).ok()?;
        // Regeneration replaces invalid entries. Unlinking here could erase
        // a concurrent writer's completed replacement.
        (data.key() == key && data.valid()).then_some(data)
    }

    pub fn save_scoped(&self, scope: &str, data: &T) -> bool {
        self.write(scope, data).is_ok()
    }

    fn write(&self, scope: &str, data: &T) -> std::io::Result<()> {
        fs::create_dir_all(&self.directory)?;
        let mut temp = tempfile::NamedTempFile::new_in(&self.directory)?;
        let mut writer = BufWriter::new(temp.as_file_mut());
        serde_json::to_writer(&mut writer, data)?;
        writer.flush()?;
        drop(writer);
        let size = temp.as_file().metadata()?.len();
        if size > MAX_RECORD {
            return Err(std::io::Error::other("Analysis record exceeds limit"));
        }
        let path = self.path(scope, data.key());
        let mut usage = USAGE.lock().unwrap_or_else(|e| e.into_inner());
        let totals = usage.get_or_insert_with(Default::default);
        let old = path.metadata().map_or(0, |m| m.len());
        temp.persist(&path)?;
        if let Some(total) = totals.get_mut(&self.directory) {
            *total = total.saturating_sub(old) + size;
            if *total <= MAX_TOTAL {
                return Ok(());
            }
        }
        let mut entries = Vec::new();
        let mut total = 0;
        for entry in fs::read_dir(&self.directory)? {
            let entry = entry?;
            let key = entry.path();
            if key.extension().is_some_and(|e| e == "json")
                && key
                    .file_stem()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.len() == 16 && n.bytes().all(|b| b.is_ascii_hexdigit()))
            {
                let meta = entry.metadata()?;
                total += meta.len();
                if key != path {
                    entries.push((meta.modified()?, key, meta.len()));
                }
            }
        }
        if total > MAX_TOTAL {
            entries.sort_unstable();
            for (_, file, len) in entries {
                if total <= MAX_TOTAL {
                    break;
                }
                fs::remove_file(file)?;
                total -= len;
            }
        }
        totals.insert(self.directory.clone(), total);
        Ok(())
    }
}
