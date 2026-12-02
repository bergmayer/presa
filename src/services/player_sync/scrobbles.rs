//! Import completed, timestamped player listens against the library's managed track IDs.
use super::*;
const LOG: &str = ".scrobbler.log";
pub(super) const RECEIPTS: &str = ".textamp-listens.json";

fn segment_name(index: u32) -> String {
    format!(".textamp-listens-v2-{index:08x}.json")
}
pub(super) fn is_segment(name: &str) -> bool {
    name.strip_prefix(".textamp-listens-v2-")
        .and_then(|s| s.strip_suffix(".json"))
        .is_some_and(|s| s.len() == 8 && s.bytes().all(|b| b.is_ascii_hexdigit()))
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
struct Listen {
    artist: String,
    album: String,
    title: String,
    number: Option<u32>,
    seconds: u64,
    start: i64,
}
impl Listen {
    fn parse(line: &str) -> Option<Self> {
        let mut f = line.split('\t');
        let (artist, album, title) = (f.next()?, f.next()?, f.next()?);
        let number = f.next()?.parse().ok().filter(|n| *n > 0);
        let seconds = f.next()?.parse().ok()?;
        if f.next()? != "L" || artist.trim().is_empty() || title.trim().is_empty() {
            return None;
        }
        let start: i64 = f.next()?.parse().ok()?;
        if start <= 0 || time::OffsetDateTime::from_unix_timestamp(start).is_err() {
            return None;
        }
        Some(Self {
            artist: artist.into(),
            album: album.into(),
            title: title.into(),
            number,
            seconds,
            start,
        })
    }
    fn matches(&self, track: &Tags) -> bool {
        fn equal(a: &str, b: &str) -> bool {
            a.trim().to_lowercase() == b.trim().to_lowercase()
        }
        equal(&self.artist, &track.artist)
            && equal(&self.title, &track.title)
            && (self.album.is_empty() || equal(&self.album, &track.album))
            && self.number.zip(track.number).is_none_or(|(a, b)| a == b)
            && track
                .seconds
                .is_none_or(|n| self.seconds == 0 || n.abs_diff(self.seconds) <= 2)
    }
}
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Tags {
    artist: String,
    album: String,
    title: String,
    number: Option<u32>,
    seconds: Option<u64>,
}
impl From<&Track> for Tags {
    fn from(track: &Track) -> Self {
        Self {
            artist: track.track_artist().into(),
            album: track.album_name().into(),
            title: track.title.clone(),
            number: track.index,
            seconds: track.duration.map(|ms| ms / 1000),
        }
    }
}
impl From<&crate::navidrome::Song> for Tags {
    fn from(song: &crate::navidrome::Song) -> Self {
        Self {
            artist: song.artist.clone().unwrap_or_default(),
            album: song.album.clone().unwrap_or_default(),
            title: song.title.clone(),
            number: song.track,
            seconds: song.duration,
        }
    }
}
pub(super) async fn file_tags(source: &str, name: &str, file: &Path) -> Result<Option<Tags>> {
    let mut track = Track::from_folder(source, name);
    let file = file.to_owned();
    crate::app::tasks::spawn_blocking(move || {
        track
            .read_file_metadata(&file)
            .ok()
            .map(|_| Tags::from(&track))
    })
    .await
    .map_err(Into::into)
}
fn possible_title(path: &str, title: &str) -> bool {
    Path::new(path)
        .file_stem()
        .and_then(|s| s.to_str())
        .is_some_and(|stem| {
            stem.to_lowercase()
                .contains(&plain_name(title).to_lowercase())
        })
}
#[derive(Clone, Serialize, Deserialize)]
enum Submission {
    Local,
    Pending,
    Submitted,
}
#[derive(Clone, Serialize, Deserialize)]
struct Receipt {
    source: String,
    submission: Submission,
}

async fn log(target: &volumes::Target) -> Result<Vec<Listen>> {
    let path = safe_path(&target.path, LOG).await?;
    if !tokio::fs::try_exists(&path).await? {
        return Ok(vec![]);
    }
    let bytes = read_limited(&path, 32 * 1024 * 1024).await?;
    let mut lines = std::str::from_utf8(&bytes)?.lines();
    ensure!(
        lines.next() == Some("#AUDIOSCROBBLER/1.1"),
        "Unrecognized player listening log"
    );
    Ok(lines.filter_map(Listen::parse).collect())
}
pub(super) async fn import(
    target: &volumes::Target,
    root: &Path,
    manifest: &mut Manifest,

    client: Option<&Client>,
    resolve: impl Fn(&str) -> crate::library::models::Track,
) -> Result<(usize, usize)> {
    let listens = log(target).await?;
    if listens.is_empty() {
        return Ok((0, 0));
    }
    let legacy = safe_path(&target.path, RECEIPTS).await?;
    let mut receipts = BTreeMap::<String, Receipt>::new();
    let mut segment = BTreeMap::<String, Receipt>::new();
    let mut number = 0u32;
    let mut path = loop {
        let candidate = safe_path(&target.path, &segment_name(number)).await?;
        if !tokio::fs::try_exists(&candidate).await? {
            break candidate;
        }
        segment = serde_json::from_slice(&read_limited(&candidate, 32 * 1024 * 1024).await?)?;
        receipts.extend(segment.clone());
        if segment.len() < 256 {
            break candidate;
        }
        segment.clear();
        number += 1;
    };
    if tokio::fs::try_exists(&legacy).await? {
        let file = legacy.clone();
        let previous: BTreeMap<String, Receipt> =
            crate::app::tasks::spawn_blocking(move || -> Result<_> {
                Ok(serde_json::from_reader(std::io::BufReader::new(
                    std::fs::File::open(file)?,
                ))?)
            })
            .await??;
        for (key, receipt) in previous {
            if receipts.contains_key(&key) {
                continue;
            }
            if segment.len() == 256 {
                persist_segment(target, &path, &segment).await?;
                number += 1;
                path = safe_path(&target.path, &segment_name(number)).await?;
                segment.clear();
            }
            receipts.insert(key.clone(), receipt.clone());
            segment.insert(key, receipt);
        }
        persist_segment(target, &path, &segment).await?;
        target.remove(&legacy).await?;
    }
    let mut tagged_by_title = BTreeMap::<String, Vec<String>>::new();
    let mut untagged = BTreeSet::new();
    for id in manifest.files.keys() {
        if let Some(tags) = manifest.listening_tags.get(id) {
            tagged_by_title
                .entry(tags.title.trim().to_lowercase())
                .or_default()
                .push(id.clone());
        } else {
            untagged.insert(id.clone());
        }
    }
    let mut imported = 0;
    let mut uncertain = 0;
    let mut catalog = BTreeMap::<_, BTreeSet<String>>::new();
    let receipt_source = client
        .and_then(|client| client.folder.as_ref())
        .map_or_else(
            || manifest.source_id.clone(),
            |folder| format!("{}:{folder}", manifest.source_id),
        );
    for listen in listens {
        // A listen may be submitted once to each current library. A receipt from
        // another Textamp library on the same player must not suppress it.
        let mut receipt_hash = md5::Context::new();
        receipt_hash.consume(receipt_source.as_bytes());
        receipt_hash.consume([0]);
        let encoded = serde_json::to_vec(&listen)?;
        receipt_hash.consume(&encoded);
        let key = format!("{:x}", receipt_hash.finalize());
        let legacy_key = format!("{:x}", md5::compute(encoded));
        if let Some(old) = receipts.get(&key).or_else(|| {
            receipts
                .get(&legacy_key)
                .filter(|old| old.source == receipt_source || old.source == manifest.source_id)
        }) {
            if matches!(old.submission, Submission::Pending) {
                uncertain += 1;
            }
            continue;
        }
        let lookup = async {
            let Some(client) = client else {
                return Ok::<_, anyhow::Error>(BTreeSet::new());
            };
            let lookup_key = (
                listen.artist.trim().to_lowercase(),
                listen.title.trim().to_lowercase(),
                (!listen.album.is_empty()).then(|| listen.album.trim().to_lowercase()),
                listen.number,
                listen.seconds,
            );
            if let Some(candidates) = catalog.get(&lookup_key) {
                return Ok(candidates.clone());
            }
            let matching_ids = |songs: Vec<crate::navidrome::Song>| {
                songs
                    .iter()
                    .filter(|song| listen.matches(&Tags::from(*song)))
                    .map(|song| song.id.clone())
                    .collect::<BTreeSet<_>>()
            };
            let query = format!("{} {}", listen.artist, listen.title);
            let mut candidates = matching_ids(client.songs(&query).await?);
            if candidates.is_empty() {
                candidates = matching_ids(client.songs(&listen.title).await?);
            }
            catalog.insert(lookup_key, candidates.clone());
            Ok(candidates)
        };
        let read_device = async {
            let mut matches = BTreeSet::new();
            let title = listen.title.trim().to_lowercase();
            let candidates: Vec<_> = untagged
                .iter()
                .filter(|id| possible_title(&manifest.files[*id].path, &title))
                .cloned()
                .collect();
            for id in candidates {
                let entry = &manifest.files[&id];
                let file = safe_path(root, &entry.path).await?;
                target.inspect(&file).await?;
                if tokio::fs::try_exists(&file).await? {
                    target.hydrate(&file).await?;
                    if let Some(tags) = file_tags(&manifest.source_id, &entry.path, &file).await? {
                        tagged_by_title
                            .entry(tags.title.trim().to_lowercase())
                            .or_default()
                            .push(id.clone());
                        untagged.remove(&id);
                        manifest.listening_tags.insert(id, tags);
                    }
                }
            }
            for id in tagged_by_title.get(&title).into_iter().flatten() {
                if listen.matches(&manifest.listening_tags[id]) {
                    matches.insert(id.clone());
                }
            }
            Ok::<_, anyhow::Error>(matches)
        };
        let (mut matches, candidates) = tokio::try_join!(read_device, lookup)?;
        matches.extend(candidates);
        if matches.len() != 1 {
            continue;
        }
        let id = matches.pop_first().unwrap();
        let start = listen.start;
        let play = crate::app::listening_history::Play {
            library: client.map(|c| {
                format!(
                    "navidrome:{}:{}",
                    manifest.source_id,
                    c.folder.as_deref().unwrap_or("all")
                )
            }),
            id: format!("player-{}-{key}", manifest.volume_uuid),
            title: listen.title.clone(),
            artist: listen.artist.clone(),
            album: listen.album.clone(),
            time: start,
            track: Some({
                let mut track = resolve(&id);
                track.title.clone_from(&listen.title);
                track.original_title = Some(listen.artist.clone());
                track.parent_title = Some(listen.album.clone());
                track
                    .duration
                    .get_or_insert(listen.seconds.saturating_mul(1000));
                track
            }),
        };
        crate::app::tasks::spawn_blocking(move || crate::app::listening_history::save(Some(play)))
            .await??;
        if segment.len() >= 256 {
            number += 1;
            path = safe_path(&target.path, &segment_name(number)).await?;
            segment.clear();
        }
        segment.insert(
            key.clone(),
            Receipt {
                source: receipt_source.clone(),
                submission: if client.is_some() {
                    Submission::Pending
                } else {
                    Submission::Local
                },
            },
        );
        persist_segment(target, &path, &segment).await?;
        if let Some(client) = client {
            client.call("scrobble",&[("id",id),("submission","true".into()),("time",(start*1000).to_string())]).await.context("Player listen submission was not confirmed. Its receipt prevents duplicate submissions")?;
            segment.get_mut(&key).unwrap().submission = Submission::Submitted;
            persist_segment(target, &path, &segment).await?;
        }
        receipts.insert(key.clone(), segment[&key].clone());
        imported += 1;
    }
    Ok((imported, uncertain))
}

async fn persist_segment(
    target: &volumes::Target,
    path: &Path,
    segment: &BTreeMap<String, Receipt>,
) -> Result<()> {
    let bytes = serde_json::to_vec(segment)?;
    ensure!(
        bytes.len() <= 32 * 1024 * 1024,
        "Player receipt segment exceeds size limit"
    );
    atomic_write(target, path, &bytes).await
}
