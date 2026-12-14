//! Write validated track pages into the ordinary atomic cache transaction.
use super::*;
use crate::library::cache::{Publication, Ticket};
use serde::ser::{Error as _, SerializeSeq};
use std::cell::RefCell;
use std::collections::HashSet;

struct TrackPages(RefCell<mpsc::Receiver<Option<Vec<Track>>>>);

impl serde::Serialize for TrackPages {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut rows = serializer.serialize_seq(None)?;
        let mut pages = self.0.borrow_mut();
        loop {
            match pages.blocking_recv() {
                Some(Some(page)) => {
                    for track in &page {
                        rows.serialize_element(track)?;
                    }
                }
                Some(None) => return rows.end(),
                None => {
                    return Err(S::Error::custom(
                        "Catalog scan interrupted before its last page",
                    ));
                }
            }
        }
    }
}

pub(crate) struct Saved {
    pub(crate) catalog: Catalog,
    pub(crate) song_ids: HashSet<String>,
}

pub(crate) async fn refresh(
    session: &mut Session,
    ticket: Ticket,
    browse: Option<BrowseRequest>,
    collect_ids: bool,
) -> anyhow::Result<Saved> {
    let observed_before = super::super::observations::now();
    super::super::discover(session).await?;
    let (send, receive) = mpsc::channel(1);
    let (ready, metadata_ready) = tokio::sync::oneshot::channel();
    let save = async {
        let mut catalog = metadata(session, observed_before).await?;
        let playlist_ticket = session
            .cache_store()
            .ok()
            .map(|store| store.ticket("playlist-list"));
        catalog = crate::app::tasks::spawn_blocking(move || {
            restore_playlists(playlist_ticket.as_ref(), &mut catalog.playlists);
            catalog
        })
        .await?;
        if let Some(request) = &browse {
            let (metadata, preview) = crate::app::tasks::spawn_blocking(move || {
                let prepared = catalog.prepare();
                let preview = prepared.browse();
                (prepared.catalog, preview)
            })
            .await?;
            catalog = metadata;
            let _ = request
                .events
                .send(Event::Effect(
                    NavAction::BrowseCatalog {
                        generation: request.generation,
                        request_id: request.request_id,
                        catalog: preview,
                    }
                    .into(),
                ))
                .await;
        }
        let has_populated_albums = catalog.albums.iter().any(|a| a.leaf_count.unwrap_or(0) > 0);
        let _ = ready.send(has_populated_albums);
        crate::app::tasks::spawn_blocking(move || {
            let snapshot = catalog.with_tracks(TrackPages(RefCell::new(receive)));
            match ticket.publish(&snapshot)? {
                Publication::Invalidated => anyhow::bail!("Catalog refresh was superseded"),
                Publication::Published {
                    cleanup: Err(error),
                } => {
                    tracing::warn!(%error, "Clean up library cache after publication");
                }
                Publication::Published { cleanup: Ok(()) } => {}
            }
            Ok::<_, anyhow::Error>(snapshot.with_tracks(Vec::new()))
        })
        .await?
    };
    let download = async {
        // On first open, publish the first track page even if artist metadata is slow.
        // With cached rows already visible, avoid competing song and album scans.
        let mut metadata_ready = metadata_ready;
        let early_evidence = if browse.is_none() {
            Some((&mut metadata_ready).await?)
        } else {
            None
        };
        let mut first_page = Vec::new();
        let mut ids = HashSet::new();
        session
            .client
            .visit_song_pages("", |songs| {
                if collect_ids {
                    ids.extend(songs.iter().map(|song| song.id.clone()));
                }
                let page: Vec<_> = songs.into_iter().map(|song| session.track(song)).collect();
                if first_page.is_empty() {
                    first_page = page.clone();
                    if let Some(request) = &browse {
                        let _ = request.events.try_send(Event::Effect(
                            NavAction::TrackPreview {
                                generation: request.generation,
                                request_id: request.request_id,
                                tracks: first_page.clone(),
                            }
                            .into(),
                        ));
                    }
                }
                let send = &send;
                async move {
                    send.send(Some(page))
                        .await
                        .map_err(|_| anyhow::anyhow!("Catalog writer stopped"))
                }
            })
            .await?;
        let has_populated_albums = match early_evidence {
            Some(evidence) => evidence,
            None => metadata_ready.await?,
        };
        anyhow::ensure!(
            !first_page.is_empty() || !has_populated_albums,
            "Navidrome returned no tracks for a library with populated albums"
        );
        // No final message on failure or cancellation. The atomic writer discards the partial file.
        send.send(None)
            .await
            .map_err(|_| anyhow::anyhow!("Catalog writer stopped"))?;
        Ok::<_, anyhow::Error>((first_page, ids))
    };
    let (mut catalog, (preview, song_ids)) = tokio::try_join!(save, download)?;
    catalog.tracks = preview;
    Ok(Saved { catalog, song_ids })
}
