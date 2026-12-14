//! OpenSubsonic transport and native metadata. No application, server, or UI dependencies.
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::time::Duration;

mod download;
pub mod models;
pub use models::*;

#[derive(Debug)]
struct ApiError {
    method: String,
    code: u64,
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Avoid echoing untrusted response bodies, which can contain credentials or HTML.
        let message = match self.code {
            40 | 41 => "Authentication failed; check account credentials",
            50 => "This account does not have permission",
            70 => "The requested item is no longer available",
            20 | 30 => "The server does not support this API version",
            10 => "The server rejected the request parameters",
            _ => "The server could not complete the request",
        };
        write!(
            f,
            "Navidrome {}: {message} (API {})",
            self.method, self.code
        )
    }
}

impl std::error::Error for ApiError {}

pub(crate) fn item_unavailable(error: &anyhow::Error, method: &str) -> bool {
    error
        .downcast_ref::<ApiError>()
        .is_some_and(|error| error.code == 70 && error.method == method)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Selection {
    pub source_id: String,
    pub folder: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Source {
    pub id: String,
    pub name: String,
    pub url: String,
    pub username: String,
    /// Folder identities saved by older versions, used to find their caches and settings.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub libraries: Vec<MusicFolder>,
}

impl Source {
    /// One saved account per server URL and username.
    pub fn same_account(&self, other: &Self) -> bool {
        self.username == other.username
            && matches!(
                (reqwest::Url::parse(self.url.trim_end_matches('/')),
                 reqwest::Url::parse(other.url.trim_end_matches('/'))),
                (Ok(a), Ok(b)) if a == b
            )
    }

    pub fn library_key(&self) -> String {
        format!("navidrome:{}:all", self.id)
    }
    /// Preserve the serialized settings key used by existing installations.
    pub(crate) fn analysis_key(&self, folder: Option<&str>) -> String {
        serde_json::to_string(&("navidrome", &self.id, &self.url, &self.username, folder))
            .expect("string tuple")
    }

    pub fn validate(&self) -> Result<()> {
        let url = reqwest::Url::parse(&self.url).context("Invalid Navidrome URL")?;
        if !matches!(url.scheme(), "https" | "http")
            || url.host_str().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            bail!("Use an http(s) server URL without credentials, query, or fragment");
        }
        if self.id.is_empty() || self.name.trim().is_empty() || self.username.trim().is_empty() {
            bail!("Navidrome requires a name, username, and unique source ID");
        }
        Ok(())
    }
}

#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    base: reqwest::Url,
    username: String,
    password: crate::util::SecretString,
    pub folder: Option<String>,
}
impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NavidromeClient")
            .field("folder", &self.folder)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Copy)]
pub(crate) enum AlbumListing {
    Omitted,
    Null,
    Supplied,
}

impl Client {
    pub fn new(
        source: &Source,
        password: crate::util::SecretString,
        folder: Option<String>,
    ) -> Result<Self> {
        source.validate()?;
        if password.is_empty() {
            bail!("Navidrome password is missing; use C in Libraries to set credentials");
        }
        Ok(Self {
            http: reqwest::Client::builder()
                .connect_timeout(Duration::from_secs(10))
                .redirect(reqwest::redirect::Policy::none())
                .build()?,
            base: reqwest::Url::parse(&format!("{}/rest/", source.url.trim_end_matches('/')))?,
            username: source.username.clone(),
            password,
            folder,
        })
    }
    pub(crate) fn host(&self) -> &str {
        self.base.host_str().expect("validated server URL")
    }
    pub fn http(&self) -> reqwest::Client {
        self.http.clone()
    }
    /// URLs are capabilities: never log or serialize the returned value.
    pub fn url(&self, method: &str, params: &[(&str, String)]) -> Result<reqwest::Url> {
        if !method.bytes().all(|c| c.is_ascii_alphanumeric()) {
            bail!("Invalid API method");
        }
        let mut url = self.base.join(method)?;
        let salt = uuid::Uuid::new_v4().simple().to_string();
        let mut input = zeroize::Zeroizing::new(self.password.to_string());
        input.push_str(&salt);
        let token = format!("{:x}", md5::compute(input.as_bytes()));
        url.query_pairs_mut()
            .extend_pairs([
                ("u", self.username.as_str()),
                ("t", token.as_str()),
                ("s", salt.as_str()),
                ("v", "1.16.1"),
                ("c", "Presa"),
                ("f", "json"),
            ])
            .extend_pairs(params.iter().map(|(k, v)| (*k, v.as_str())));
        Ok(url)
    }
    /// Select the original file or ask the server for a maximum streaming bitrate.
    pub fn stream_url(&self, song_id: &str, max_kbps: u32) -> Result<reqwest::Url> {
        let mut params = vec![("id", song_id.to_owned())];
        if max_kbps == 0 {
            params.push(("format", "raw".into()));
        } else {
            params.push(("maxBitRate", max_kbps.to_string()));
        }
        self.url("stream", &params)
    }
    pub async fn call(&self, method: &str, params: &[(&str, String)]) -> Result<Value> {
        self.call_with_deadline(method, params, Duration::from_secs(30))
            .await
    }
    async fn call_with_deadline(
        &self,
        method: &str,
        params: &[(&str, String)],
        deadline: Duration,
    ) -> Result<Value> {
        let write = matches!(
            method,
            "createPlaylist"
                | "updatePlaylist"
                | "deletePlaylist"
                | "star"
                | "unstar"
                | "setRating"
                | "scrobble"
                | "savePlayQueue"
        );
        let read_only =
            method.starts_with("get") || matches!(method, "ping" | "search3" | "findSonicPath");
        let mut retried = false;
        let body = loop {
            let request = if method == "getLyricsBySongId" {
                let mut url = self.url(method, params)?;
                let form = url.query_pairs().into_owned().collect::<Vec<_>>();
                url.set_query(None);
                self.http.post(url).form(&form)
            } else if write {
                self.http.post(self.url(method, &[])?).form(params)
            } else {
                self.http.get(self.url(method, params)?)
            };
            match self.read(request, 32 * 1024 * 1024, deadline).await {
                Ok(body) => break body,
                // artists() recovers with smaller pages instead of repeating the whole index.
                Err(error)
                    if read_only
                        && method != "getArtists"
                        && !(deadline == CATALOG_DEADLINE
                            && matches!(method, "search3" | "getAlbumList2"))
                        && !retried
                        && interrupted_request(&error) =>
                {
                    retried = true;
                    tracing::warn!(%error, "Retrying interrupted Navidrome {method} request once");
                    tokio::time::sleep(Duration::from_secs(2)).await;
                }
                Err(error) => return Err(error.context(format!("Navidrome {method}"))),
            }
        };
        let mut value: Value = if body.len() > 256 * 1024 {
            tokio::task::spawn_blocking(move || serde_json::from_slice(&body)).await?
        } else {
            serde_json::from_slice(&body)
        }
        .context("Navidrome returned malformed JSON")?;
        let response = value
            .get_mut("subsonic-response")
            .context("Missing Subsonic response")?;
        match response.get("status").and_then(Value::as_str) {
            Some("ok") => Ok(response.take()),
            Some("failed") => Err(ApiError {
                method: method.to_owned(),
                code: response["error"]["code"].as_u64().unwrap_or(0),
            }
            .into()),
            _ => bail!("Navidrome returned an invalid response status"),
        }
    }
    pub async fn bytes(&self, url: reqwest::Url, limit: usize) -> Result<Vec<u8>> {
        self.read(self.http.get(url), limit, Duration::from_secs(30))
            .await
    }
    async fn read(
        &self,
        request: reqwest::RequestBuilder,
        limit: usize,
        deadline: Duration,
    ) -> Result<Vec<u8>> {
        tokio::time::timeout(deadline, async {
            let mut response = request
                .timeout(deadline)
                .send()
                .await
                .map_err(|e| e.without_url())?;
            if response.status() != reqwest::StatusCode::OK {
                return Err(HttpFailure(response.status()).into());
            }
            if response.content_length().is_some_and(|n| n > limit as u64) {
                bail!("Response exceeds size limit");
            }
            let mut bytes = Vec::new();
            while let Some(chunk) = response.chunk().await.map_err(|e| e.without_url())? {
                if bytes.len().saturating_add(chunk.len()) > limit {
                    bail!("Response exceeds size limit");
                }
                bytes.extend_from_slice(&chunk);
            }
            Ok(bytes)
        })
        .await
        .context("Navidrome request timed out")?
    }
    pub fn scope(&self) -> Vec<(&'static str, String)> {
        self.folder
            .iter()
            .map(|id| ("musicFolderId", id.clone()))
            .collect()
    }
    pub async fn folders(&self) -> Result<Vec<MusicFolder>> {
        let value = self.call("getMusicFolders", &[]).await?;
        array(&value["musicFolders"], "musicFolder")
    }
    /// A track credit can identify a performer omitted from the album-artist index.
    /// Only a unique exact name in a complete result set can identify that performer.
    pub(crate) async fn performer(&self, name: &str) -> Result<Option<Artist>> {
        const LIMIT: usize = 100;
        let mut params = self.scope();
        params.extend([
            ("query", name.to_owned()),
            ("artistCount", LIMIT.to_string()),
            ("albumCount", "0".into()),
            ("songCount", "0".into()),
        ]);
        let response = self.call("search3", &params).await?;
        let rows = array::<Artist>(&response["searchResult3"], "artist")?;
        if rows.len() >= LIMIT {
            return Ok(None);
        }
        let name = name.trim().to_lowercase();
        let mut matches = rows.into_iter().filter(|artist| {
            !artist.id.is_empty() && artist.id != "-1" && artist.name.trim().to_lowercase() == name
        });
        let first = matches.next();
        Ok(if matches.next().is_none() {
            first
        } else {
            None
        })
    }
    pub async fn artists(&self) -> Result<Vec<Artist>> {
        let value = match self.call("getArtists", &self.scope()).await {
            Ok(value) => value,
            Err(error) if temporary_read_failure(&error) => {
                tracing::warn!(%error, "Artist index request failed; requesting artist pages");
                let mut params = self.scope();
                params.extend([
                    ("query", String::new()),
                    ("songCount", "0".into()),
                    ("albumCount", "0".into()),
                ]);
                let artists = self
                    .pages(
                        "search3",
                        "searchResult3",
                        "artist",
                        params,
                        "artistCount",
                        "artistOffset",
                    )
                    .await
                    .context("Navidrome paged artist recovery")?;
                // Some compatible servers omit artists for an empty search. That is
                // insufficient evidence to replace a saved index with an empty one.
                if artists.is_empty() {
                    return Err(error);
                }
                return Ok(artists);
            }
            Err(error) => return Err(error),
        };
        let groups: Vec<Value> = array(&value["artists"], "index")?;
        let mut artists = Vec::new();
        for group in groups {
            artists.extend(array::<Artist>(&group, "artist")?);
        }
        Ok(artists)
    }
    pub async fn albums(&self, kind: &str, extra: &[(&str, String)]) -> Result<Vec<Album>> {
        let mut params = self.scope();
        params.extend_from_slice(extra);
        params.push(("type", kind.into()));
        self.pages(
            "getAlbumList2",
            "albumList2",
            "album",
            params,
            "size",
            "offset",
        )
        .await
    }
    pub async fn artist(&self, id: &str) -> Result<Artist> {
        object(
            &self.call("getArtist", &[("id", id.into())]).await?,
            "artist",
        )
    }
    pub async fn album(&self, id: &str) -> Result<Album> {
        Ok(self.album_detail(id).await?.0)
    }

    pub(crate) async fn album_detail(&self, id: &str) -> Result<(Album, AlbumListing)> {
        let mut response = self.call("getAlbum", &[("id", id.into())]).await?;
        let album = response
            .get_mut("album")
            .and_then(Value::as_object_mut)
            .context("Missing album response")?;
        let listing = match album.get("song") {
            None => AlbumListing::Omitted,
            Some(Value::Null) => {
                album.remove("song");
                AlbumListing::Null
            }
            Some(Value::Array(_)) => AlbumListing::Supplied,
            _ => bail!("Malformed album song list"),
        };
        Ok((object(&response, "album")?, listing))
    }

    pub async fn song(&self, id: &str) -> Result<Song> {
        object(&self.call("getSong", &[("id", id.into())]).await?, "song")
    }
    pub async fn playlists(&self) -> Result<Vec<Playlist>> {
        array(
            &self
                .call_with_deadline("getPlaylists", &[], CATALOG_DEADLINE)
                .await?["playlists"],
            "playlist",
        )
    }
    pub async fn playlist(&self, id: &str) -> Result<Playlist> {
        object(
            &self.call("getPlaylist", &[("id", id.into())]).await?,
            "playlist",
        )
    }
    pub async fn songs(&self, query: &str) -> Result<Vec<Song>> {
        self.song_pages(query, std::convert::identity).await
    }
    pub(crate) async fn song_pages<T: Send>(
        &self,
        query: &str,
        mut project: impl FnMut(Vec<Song>) -> Vec<T> + Send,
    ) -> Result<Vec<T>> {
        let mut rows = Vec::new();
        self.visit_song_pages(query, |page| {
            rows.extend(project(page));
            std::future::ready(Ok(()))
        })
        .await?;
        Ok(rows)
    }
    pub(crate) async fn visit_song_pages<F>(
        &self,
        query: &str,
        visit: impl FnMut(Vec<Song>) -> F + Send,
    ) -> Result<()>
    where
        F: Future<Output = Result<()>> + Send,
    {
        let mut params = self.scope();
        params.extend([
            ("query", query.into()),
            ("artistCount", "0".into()),
            ("albumCount", "0".into()),
        ]);
        self.visit_pages(
            "search3",
            ("searchResult3", "song"),
            params,
            "songCount",
            "songOffset",
            visit,
        )
        .await
    }
    pub async fn pages<T: DeserializeOwned>(
        &self,
        method: &str,
        root: &str,
        field: &str,
        params: Vec<(&str, String)>,
        count: &str,
        offset: &str,
    ) -> Result<Vec<T>> {
        let mut rows = Vec::new();
        self.visit_pages(
            method,
            (root, field),
            params,
            count,
            offset,
            |page: Vec<T>| {
                rows.extend(page);
                std::future::ready(Ok(()))
            },
        )
        .await?;
        Ok(rows)
    }
    async fn visit_pages<T: DeserializeOwned, F: Future<Output = Result<()>>>(
        &self,
        method: &str,
        response: (&str, &str),
        params: Vec<(&str, String)>,
        count: &str,
        offset: &str,
        mut visit: impl FnMut(Vec<T>) -> F,
    ) -> Result<()> {
        let (root, field) = response;
        let mut seen = std::collections::HashSet::new();
        use futures::{StreamExt, stream};

        let read = |start: usize, size: usize| {
            let mut query = params.clone();
            query.push((count, size.to_string()));
            query.push((offset, start.to_string()));
            async move {
                let mut value = self
                    .call_with_deadline(method, &query, CATALOG_DEADLINE)
                    .await?;
                let container = value
                    .get_mut(root)
                    .and_then(Value::as_object_mut)
                    .with_context(|| format!("Missing response container for {field}"))?;
                match container.remove(field) {
                    Some(Value::Array(rows)) => {
                        anyhow::ensure!(
                            rows.len() <= size,
                            "Server exceeded the requested {field} page size"
                        );
                        Ok(rows)
                    }
                    None => Ok(Vec::new()),
                    _ => bail!("Malformed {field} list"),
                }
            }
        };
        let fetch = |page: usize| async move {
            let start = page * 500;
            match read(start, 500).await {
                Err(error) if temporary_read_failure(&error) => {
                    tracing::warn!(
                        method,
                        field,
                        start,
                        "Retrying catalog page in smaller requests"
                    );
                    tokio::time::sleep(Duration::from_secs(2)).await;
                    let mut rows = Vec::new();
                    for position in (start..start + 500).step_by(100) {
                        let batch = read(position, 100)
                            .await
                            .with_context(|| format!("Reading {field} at offset {position}"))?;
                        let last = batch.len() < 100;
                        rows.extend(batch);
                        if last {
                            break;
                        }
                    }
                    Ok(rows)
                }
                result => result,
            }
        };
        // Small collections need only one request. Larger collections overlap at
        // most four read-only pages, consuming results in offset order. Dropping
        // the stream cancels speculative reads after the final page or an error.
        let first = fetch(0).await?;
        let pages = stream::once(std::future::ready(Ok(first)))
            .chain(stream::iter(1..=2000).map(fetch).buffered(4));
        futures::pin_mut!(pages);
        let mut remaining = 1_000_000;
        let mut previous = None;
        while let Some(batch) = pages.next().await {
            let batch = batch?;
            anyhow::ensure!(
                batch.len() <= remaining,
                "Navidrome catalog exceeds the supported request limit"
            );
            remaining -= batch.len();
            let count = batch.len();
            if count == 0
                && let Some(last) = previous.as_deref()
            {
                // An overlapping read distinguishes a page boundary from a missing response.
                let tail = read(1_000_000 - remaining - 1, 2).await?;
                anyhow::ensure!(
                    tail.len() == 1 && tail[0]["id"].as_str() == Some(last),
                    "Unconfirmed end of {field} list"
                );
            }
            previous = batch
                .last()
                .and_then(|r| r["id"].as_str())
                .map(str::to_owned);
            let mut decoded = Vec::with_capacity(count);
            for item in batch {
                let id = item["id"]
                    .as_str()
                    .filter(|id| !id.trim().is_empty())
                    .context("Item has no nonempty ID")?;
                if !seen.insert(id.to_owned()) {
                    bail!(
                        "Navidrome pagination repeated an item; retry after the library scan finishes"
                    );
                }
                decoded.push(serde_json::from_value(item).context("Invalid Navidrome item")?);
            }
            visit(decoded).await?;
            if count < 500 {
                return Ok(());
            }
        }
        bail!("Navidrome catalog exceeds the supported request limit")
    }
}

#[derive(Debug, thiserror::Error)]
#[error("HTTP {0}")]
struct HttpFailure(reqwest::StatusCode);

pub(crate) fn temporary_read_failure(error: &anyhow::Error) -> bool {
    interrupted_request(error)
        || error.downcast_ref::<HttpFailure>().is_some_and(|failure| {
            failure.0.is_server_error() || matches!(failure.0.as_u16(), 408 | 429)
        })
}

const CATALOG_DEADLINE: Duration = Duration::from_secs(180);

pub(crate) fn interrupted_request(error: &anyhow::Error) -> bool {
    error
        .downcast_ref::<reqwest::Error>()
        .is_some_and(|e| e.is_connect() || e.is_timeout() || e.is_body() || e.is_request())
        || error
            .downcast_ref::<tokio::time::error::Elapsed>()
            .is_some()
}

pub fn object<T: DeserializeOwned>(value: &Value, field: &str) -> Result<T> {
    T::deserialize(
        value
            .get(field)
            .with_context(|| format!("Missing {field} response"))?,
    )
    .with_context(|| format!("Malformed {field} response"))
}
pub fn array<T: DeserializeOwned>(value: &Value, field: &str) -> Result<Vec<T>> {
    if !value.is_object() {
        bail!("Missing response container for {field}");
    }
    match value.get(field) {
        None => Ok(Vec::new()),
        Some(items) => {
            Vec::<T>::deserialize(items).with_context(|| format!("Malformed {field} list"))
        }
    }
}
