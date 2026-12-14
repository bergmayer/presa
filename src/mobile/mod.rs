//! Native phone adapter. The application session remains the sole mutable domain owner.
mod commands;
mod projection;

use crate::{app::runtime::Session, audio::AudioPlayer};
use futures::{StreamExt, stream::FuturesUnordered};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    sync::{Arc, Mutex},
    thread::JoinHandle,
    time::Duration,
};
use tokio::sync::mpsc;

/// Launch configuration supplied before the native bridge opens a profile.
#[derive(Default, Deserialize)]
pub struct Options {
    /// Use the silent backend for deterministic simulator interaction checks.
    #[serde(default)]
    pub silent: bool,
}

#[derive(Default)]
struct Updates {
    model: Option<projection::Model>,
    player: Option<Value>,
    position: Option<u64>,
    visualization: Option<Value>,
    lyrics: Option<Value>,
    error: Option<String>,
    failed: bool,
    browser_url: Option<String>,
    search_epoch: Option<u64>,
    external_search: Option<crate::services::external_search::Destination>,
    assets: Arc<std::collections::HashMap<String, Arc<Vec<u8>>>>,
}

impl Updates {
    fn has_payload(&self) -> bool {
        self.model.is_some()
            || self.player.is_some()
            || self.position.is_some()
            || self.visualization.is_some()
            || self.lyrics.is_some()
            || self.error.is_some()
            || self.failed
            || self.browser_url.is_some()
            || self.search_epoch.is_some()
            || self.external_search.is_some()
    }
}

struct UpdateMailbox {
    pending: Mutex<Updates>,
    ready: Box<dyn Fn() + Send + Sync>,
}

impl UpdateMailbox {
    fn publish(&self, write: impl FnOnce(&mut Updates)) {
        let should_signal = if let Ok(mut pending) = self.pending.lock() {
            let was_empty = !pending.has_payload();
            write(&mut pending);
            was_empty && pending.has_payload()
        } else {
            false
        };
        if should_signal {
            (self.ready)();
        }
    }
}

/// A completed lookup can outlive its source or a newer search.
#[derive(Default)]
struct SearchRequests {
    source: u64,
    sequence: u64,
}

impl SearchRequests {
    fn begin(&mut self, source: u64, output: &UpdateMailbox) -> (u64, u64) {
        self.source = source;
        self.sequence = self.sequence.wrapping_add(1);
        output.publish(|updates| {
            updates.external_search = None;
            updates.search_epoch = Some(self.sequence);
        });
        (self.source, self.sequence)
    }

    fn publish(
        &self,
        identity: (u64, u64),
        source: u64,
        destination: crate::services::external_search::Destination,
        output: &UpdateMailbox,
    ) {
        if identity == (source, self.sequence) && source == self.source {
            output.publish(|updates| updates.external_search = Some(destination));
        }
    }
}

/// Thread-safe command port to one shared application runtime.
pub struct Client {
    sender: mpsc::UnboundedSender<commands::Command>,
    updates: Arc<UpdateMailbox>,
    previous_model: Mutex<Option<projection::Model>>,
    model_revision: std::sync::atomic::AtomicU64,
    worker: Option<JoinHandle<()>>,
}

impl Client {
    /// Start a session and signal the client when an empty update mailbox becomes ready.
    /// The callback runs outside the mailbox lock and must return promptly.
    /// # Errors
    /// Returns thread creation errors. Runtime failures are delivered by `drain`.
    pub fn start_notifying(
        options: Options,
        output_session: impl Fn(bool) -> anyhow::Result<()> + Send + 'static,
        ready: impl Fn() + Send + Sync + 'static,
    ) -> anyhow::Result<Self> {
        let (sender, receiver) = mpsc::unbounded_channel();
        let updates = Arc::new(UpdateMailbox {
            pending: Mutex::new(Updates::default()),
            ready: Box::new(ready),
        });
        let output = updates.clone();
        let worker = std::thread::Builder::new()
            .name("presa-mobile".into())
            .spawn(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    tokio::runtime::Builder::new_multi_thread()
                        .worker_threads(2)
                        .enable_all()
                        .build()
                        .map_err(anyhow::Error::from)
                        .and_then(|runtime| {
                            let result =
                                runtime.block_on(run(options, output_session, receiver, &output));
                            runtime.shutdown_timeout(Duration::from_secs(3));
                            result
                        })
                }));
                let failure = match result {
                    Ok(Ok(())) => None,
                    Ok(Err(error)) => Some(error.to_string()),
                    Err(_) => Some("The Presa session stopped unexpectedly".into()),
                };
                if let Some(error) = failure {
                    output.publish(|updates| {
                        updates.failed = true;
                        updates.error = Some(error);
                    });
                }
            })?;
        Ok(Self {
            sender,
            updates,
            previous_model: Default::default(),
            model_revision: Default::default(),
            worker: Some(worker),
        })
    }

    /// Decode and enqueue an input without blocking the main UI thread.
    /// # Errors
    /// Rejects invalid input or a closed session.
    pub fn send(&self, json: &str) -> anyhow::Result<()> {
        self.sender.send(serde_json::from_str(json)?)?;
        Ok(())
    }

    /// Take coalesced updates. An absent model leaves native scroll and navigation intact.
    pub fn drain(&self) -> Value {
        let (
            model,
            player,
            position,
            visualization,
            lyrics,
            error,
            failed,
            browser_url,
            search_epoch,
            external_search,
        ) = {
            let Ok(mut updates) = self.updates.pending.lock() else {
                return json!({"error": "The application session is unavailable"});
            };
            if !updates.has_payload() {
                return Value::Null;
            }
            (
                updates.model.take(),
                updates.player.take(),
                updates.position.take(),
                updates.visualization.take(),
                updates.lyrics.take(),
                updates.error.take(),
                std::mem::take(&mut updates.failed),
                updates.browser_url.take(),
                updates.search_epoch.take(),
                updates.external_search.take(),
            )
        };
        let mut columns = None;
        let mut retained = Vec::new();
        let mut revision = None;
        let mut queue_updates = None;
        let mut base_revision = None;
        let model = model.and_then(|current| {
            let mut previous = self
                .previous_model
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let same_library = previous
                .as_ref()
                .filter(|old| old.body["libraryGeneration"] == current.body["libraryGeneration"]);
            let same_queue = same_library.is_some_and(|old| {
                Arc::ptr_eq(&old.queue, &current.queue) || old.queue == current.queue
            });
            let same_history = same_library.is_some_and(|old| {
                Arc::ptr_eq(&old.history, &current.history) || old.history == current.history
            });
            if same_queue
                && same_history
                && let Some(old) = previous.as_ref()
            {
                columns = column_changes(&old.body, &current.body);
            }
            if !same_queue && let Some(old) = same_library {
                queue_updates = changed_rows(
                    old.queue.iter().map(Arc::as_ref),
                    current.queue.iter().map(Arc::as_ref),
                );
            }
            let full = columns.is_none().then(|| {
                let mut model = current.body.clone();
                model["queue"] =
                    if (same_queue || queue_updates.is_some()) && !current.queue.is_empty() {
                        retained.push("queue");
                        json!([])
                    } else {
                        Value::Array(current.queue.iter().map(|row| (**row).clone()).collect())
                    };
                model["history"] = if same_history
                    && current
                        .history
                        .as_array()
                        .is_some_and(|rows| !rows.is_empty())
                {
                    retained.push("history");
                    json!([])
                } else {
                    (*current.history).clone()
                };
                model
            });
            let base = self
                .model_revision
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            revision = Some(base.wrapping_add(1));
            if columns.is_some() || !retained.is_empty() {
                base_revision = Some(base);
            }
            *previous = Some(current);
            full
        });
        // Move the existing JSON trees into the response; serializing them into
        // another Value here would allocate the full snapshot again.
        Value::Object(serde_json::Map::from_iter([
            ("model".into(), model.unwrap_or(Value::Null)),
            ("modelRevision".into(), json!(revision)),
            ("baseRevision".into(), json!(base_revision)),
            ("columnUpdates".into(), columns.unwrap_or(Value::Null)),
            ("queueUpdates".into(),queue_updates.unwrap_or(Value::Null)),
            ("retainedSections".into(), json!(retained)),
            ("player".into(), player.unwrap_or(Value::Null)),
            ("position".into(), json!(position)),
            ("visualization".into(), visualization.unwrap_or(Value::Null)),
            ("lyrics".into(), lyrics.unwrap_or(Value::Null)),
            ("error".into(), json!(error)),
            ("failed".into(), json!(failed)),
            ("browserURL".into(), json!(browser_url)),
            ("searchEpoch".into(), json!(search_epoch)),
            ("externalSearch".into(), json!(external_search.map(|request| json!({
                "label": request.label,
                "url": request.native_url.as_ref().unwrap_or(&request.web_url),
                "webURL": request.web_url,
                "requiresApp": request.target == crate::services::external_search::SearchTarget::AppleMusic
            })))),
        ]))
    }

    /// The serial client rejected an update. Reissue the most recent full model.
    pub fn resync(&self) {
        let model = self
            .previous_model
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        self.updates.publish(|updates| {
            if updates.model.is_none() {
                updates.model = model;
            }
        });
    }

    /// Return already-cached artwork; network access stays in the shared source boundary.
    pub fn asset(&self, id: &str) -> Option<Arc<Vec<u8>>> {
        self.updates.pending.lock().ok()?.assets.get(id).cloned()
    }
}
/// Prepare ANSI cells from immutable artwork, without acquiring the live session.
pub fn character_art(bytes: &[u8], mode: &str) -> Option<Value> {
    character_art_image(&image::load_from_memory(bytes).ok()?, mode)
}

/// Render pixels sampled by the host decoder in RGBA byte order.
pub fn character_art_rgba(width: u32, height: u32, rgba: Vec<u8>, mode: &str) -> Option<Value> {
    if width == 0 || height == 0 {
        return None;
    }
    let image = image::RgbaImage::from_raw(width, height, rgba)?;
    character_art_image(&image::DynamicImage::ImageRgba8(image), mode)
}

fn character_art_image(image: &image::DynamicImage, mode: &str) -> Option<Value> {
    let mode = crate::app::state::ArtworkMode::from_config(mode);
    let (width, height, cells) = crate::media::character_art::character_cells(image, mode)?;
    Some(json!({"width": width, "height": height, "cells": cells}))
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.sender.send(commands::Command::Shutdown);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn changed_rows<'a>(
    before: impl ExactSizeIterator<Item = &'a Value>,
    after: impl ExactSizeIterator<Item = &'a Value>,
) -> Option<Value> {
    if before.len() != after.len() {
        return None;
    }
    let mut changed = Vec::new();
    for (offset, (a, b)) in before.zip(after).enumerate() {
        if std::ptr::eq(a, b) {
            continue;
        }
        if a.get("id")?.as_str()? != b.get("id")?.as_str()? {
            return None;
        }
        if a != b {
            changed.push(json!({"offset":offset,"row":b}));
        }
    }
    Some(Value::Array(changed))
}

/// A patch is relative to the last snapshot drained by this client. Changing the
/// navigation root, column order or any other model field requires a full snapshot.
fn column_changes(old: &Value, current: &Value) -> Option<Value> {
    fn same_except(a: &Value, b: &Value, field: &str) -> bool {
        a.as_object().zip(b.as_object()).is_some_and(|(a, b)| {
            a.len() == b.len() && a.iter().all(|(k, v)| k == field || b.get(k) == Some(v))
        })
    }
    if !same_except(old, current, "columns") {
        return None;
    }
    let before = old["columns"].as_array()?;
    let after = current["columns"].as_array()?;
    if before.len() != after.len() {
        return None;
    }
    let mut changes = Vec::new();
    for (a, b) in before.iter().zip(after) {
        if a["id"] != b["id"] {
            return None;
        }
        if a == b {
            continue;
        }
        if same_except(a, b, "rows")
            && let Some(changed) =
                changed_rows(a["rows"].as_array()?.iter(), b["rows"].as_array()?.iter())
        {
            changes.push(json!({"id":b["id"],"rows":changed}));
        } else {
            changes.push(json!({"id":b["id"],"column":b}));
        }
    }
    Some(Value::Array(changes))
}

#[cfg(test)]
mod column_update_tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn notifications_coalesce_until_drain_and_resync_signals_again() {
        let signals = Arc::new(AtomicUsize::new(0));
        let count = signals.clone();
        let updates = Arc::new(UpdateMailbox {
            pending: Mutex::new(Updates::default()),
            ready: Box::new(move || {
                count.fetch_add(1, Ordering::Relaxed);
            }),
        });
        let (sender, _receiver) = mpsc::unbounded_channel();
        let client = Client {
            sender,
            updates: updates.clone(),
            previous_model: Default::default(),
            model_revision: Default::default(),
            worker: None,
        };
        updates.publish(|pending| {
            pending.model = Some(projection::Model {
                body: json!({"columns": []}),
                queue: Arc::default(),
                history: Arc::new(json!([])),
            })
        });
        updates.publish(|pending| pending.position = Some(125));
        assert_eq!(signals.load(Ordering::Relaxed), 1);
        assert_eq!(client.drain()["position"], 125);
        assert!(client.drain().is_null());

        client.resync();
        assert_eq!(signals.load(Ordering::Relaxed), 2);
        assert_eq!(
            client.drain()["model"],
            json!({"columns": [], "queue": [], "history": []})
        );
    }

    #[test]
    fn retaining_one_section_and_resync_preserve_the_mobile_wire_contract() {
        let updates = Arc::new(UpdateMailbox {
            pending: Mutex::new(Updates::default()),
            ready: Box::new(|| {}),
        });
        let (sender, _receiver) = mpsc::unbounded_channel();
        let client = Client {
            sender,
            updates: updates.clone(),
            previous_model: Default::default(),
            model_revision: Default::default(),
            worker: None,
        };
        let body = json!({"columns": [], "libraryGeneration": 1});
        let history = Arc::new(json!(["history"]));
        let publish = |queue: Value| {
            updates.publish(|pending| {
                pending.model = Some(projection::Model {
                    body: body.clone(),
                    queue: Arc::new(
                        queue
                            .as_array()
                            .unwrap()
                            .iter()
                            .cloned()
                            .map(Arc::new)
                            .collect(),
                    ),
                    history: history.clone(),
                });
            })
        };

        publish(json!(["first"]));
        let first = client.drain();
        assert_eq!(first["model"]["history"], *history);
        publish(json!(["second"]));
        let edit = client.drain();
        assert_eq!(edit["baseRevision"], first["modelRevision"]);
        assert_eq!(edit["retainedSections"], json!(["history"]));
        assert_eq!(edit["model"]["queue"], json!(["second"]));
        assert_eq!(edit["model"]["history"], json!([]));

        client.resync();
        let recovered = client.drain();
        assert!(recovered["baseRevision"].is_null());
        assert_eq!(recovered["model"]["queue"], json!(["second"]));
        assert_eq!(recovered["model"]["history"], *history);
        publish(json!([{"id":"song:0","selected":true},{"id":"song:1","selected":false}]));
        let base = client.drain();
        publish(json!([{"id":"song:0","selected":false},{"id":"song:1","selected":false}]));
        let patch = client.drain();
        assert_eq!(patch["baseRevision"], base["modelRevision"]);
        assert_eq!(
            patch["queueUpdates"],
            json!([{"offset":0,"row":{"id":"song:0","selected":false}}])
        );
        assert_eq!(patch["model"]["queue"], json!([]));
    }

    #[test]
    fn cover_changes_send_only_the_changed_row_and_source_switches_send_full_models() {
        let base = json!({"libraryNavigationId":"first","queue":[1],"columns":[{"id":"albums","rows":[{"id":"a","artwork":"old"},{"id":"b","artwork":"unchanged"}]}]});
        let mut next = base.clone();
        next["columns"][0]["rows"][0]["artwork"] = json!("new");
        let patches = column_changes(&base, &next).unwrap();
        assert_eq!(
            patches,
            json!([{"id":"albums","rows":[{"offset":0,"row":{"id":"a","artwork":"new"}}]}])
        );
        next["libraryNavigationId"] = json!("second");
        assert!(column_changes(&base, &next).is_none());
    }
}

/// Only these events can reuse indexes from the previous published catalog.
fn preserves_column_items(event: &crate::app::Event) -> bool {
    use crate::app::Event;
    match event {
        Event::Tick | Event::Artwork(_) => true,
        Event::LibraryResult { event, .. } => preserves_column_items(event),
        _ => false,
    }
}

async fn run(
    options: Options,
    output_session: impl Fn(bool) -> anyhow::Result<()> + Send + 'static,
    mut inputs: mpsc::UnboundedReceiver<commands::Command>,
    output: &UpdateMailbox,
) -> anyhow::Result<()> {
    let mut first_library = Some(std::time::Instant::now());
    let _lock = crate::util::ProcessLock::acquire()?;
    let _logging = crate::util::setup_logging(false);
    let config = crate::config::load_config()?;
    let audio = if options.silent {
        AudioPlayer::new_without_audio()
    } else {
        AudioPlayer::with_deferred_output(output_session)
    };
    let mut session = Session::with_audio(config, audio);
    session.state.library_playback_view = Some(crate::app::state::View::NowPlaying);
    session.state.visualizers_available = false;
    session.state.playback_waveform_available = true;
    let context = session.task_context();
    context.run(async {
        session.initialize().await?;
        let mut adapter = commands::Adapter::default();
        let mut assets = projection::Assets::default();
        const RESPONSIVE_TICK: Duration = Duration::from_millis(250);
        const BACKGROUND_IDLE_TICK: Duration = Duration::from_secs(2);
        let mut clock = tokio::time::interval(RESPONSIVE_TICK);
        clock.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut foreground = true;
        let mut responsive_clock = true;
        let mut publish = tokio::time::interval(Duration::from_millis(50));
        publish.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut dirty = true;
        let mut unchanged_items = false;
        let mut last_position = None;
        let mut searches = FuturesUnordered::new();
        let mut search_requests = SearchRequests::default();
        loop {
            let needs_responsive_clock = foreground
                || matches!(
                    session.state.playback.status,
                    crate::app::PlayStatus::Playing | crate::app::PlayStatus::Buffering
                );
            if needs_responsive_clock != responsive_clock {
                let period = if needs_responsive_clock {
                    RESPONSIVE_TICK
                } else {
                    BACKGROUND_IDLE_TICK
                };
                clock = tokio::time::interval(period);
                clock.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                responsive_clock = needs_responsive_clock;
            }
            let mut actions = tokio::select! {
                Some((identity, destination)) = searches.next(), if !searches.is_empty() => {
                    search_requests.publish(identity, session.state.library_generation, destination, output);
                    vec![]
                }
                input = inputs.recv() => {
                    let Some(input) = input else { break; };
                    if matches!(input, commands::Command::Shutdown) { break; }
                    if let commands::Command::HostVisibility { foreground: visible } = input {
                        foreground = visible;
                        continue;
                    }
                    dirty = true;
                    unchanged_items &= matches!(input, commands::Command::Viewport { .. } | commands::Command::Artwork { .. });
                    adapter.handle(input, &mut session.state)
                }
                event = session.completions.recv() => {
                    let Some(event) = event else { break; };
                    dirty = true;
                    unchanged_items &= preserves_column_items(&event);
                    crate::app::runtime::reduce(event, &mut session.state, &session.config, &session.events)
                }
                _ = clock.tick() => {
                    let notices = session.state.notifications.clone();
                    let activity = crate::app::activity::message(&session.state).map(str::to_owned);
                    let mut actions = vec![];
                    for event in session.poll() {
                        if !matches!(event, crate::app::Event::Tick) { dirty = true; }
                        unchanged_items &= preserves_column_items(&event);
                        actions.extend(crate::app::runtime::reduce(event, &mut session.state, &session.config, &session.events));
                    }
                    use crate::app::state::VisualizerTab;
                    let animated = !matches!(session.state.visualizer_tab, VisualizerTab::Waveform | VisualizerTab::Spectrogram);
                    if adapter.visualizer_open && animated && session.state.playback.status == crate::app::PlayStatus::Playing && !dirty {
                        let frame = projection::visualization(&session.state);
                        output.publish(|updates| updates.visualization = Some(frame));
                    }
                    let position = session.state.playback.position_ms;
                    if !dirty && last_position != Some(position) {
                        let lyrics = last_position.and_then(|previous|
                            crate::app::lyrics::playback_update(&session.state, previous)
                        );
                        output.publish(|updates| {
                            if let Some(lyrics) = lyrics { updates.lyrics = Some(json!(lyrics)); }
                            if let Some(player) = updates.player.as_mut() {
                                player["position"] = json!(position);
                            } else {
                                updates.position = Some(position);
                            }
                        });
                        last_position = Some(position);
                    }
                    if !actions.is_empty() || notices != session.state.notifications
                        || activity.as_deref() != crate::app::activity::message(&session.state) { dirty = true; }
                    actions
                }
                _ = publish.tick(), if dirty => {
                    crate::app::sources::navidrome::commands::reconcile_favorite(&mut session.state, &session.events);
                    adapter.sync(&session.state);
                    if !projection::library_loading(&session.state) && let Some(started) = first_library.take() {
                        tracing::info!(elapsed_ms = started.elapsed().as_millis(), "Mobile library ready");
                    }
                    let model = projection::project(&session.state, &mut adapter, &mut assets, unchanged_items);
                    unchanged_items = true;
                    let player = projection::player(&session.state, &mut assets);
                    let visualization = adapter.visualizer_open.then(|| projection::visualization(&session.state));
                    output.publish(|updates| {
                        updates.visualization = visualization;
                        updates.model = Some(model);
                        updates.lyrics = None;
                        updates.player = Some(player);
                        updates.assets = assets.bytes.clone();
                        updates.position = None;
                        last_position = Some(session.state.playback.position_ms);
                    });
                    dirty = false;
                    vec![]
                }
            };
            actions.extend(adapter.take_home_action(&mut session.state));
            for action in actions {
                unchanged_items &= matches!(action, crate::app::Action::System(crate::app::action::SystemAction::LoadAlbumArt(_)));
                if let crate::app::Action::System(crate::app::action::SystemAction::OpenBrowser(url)) = action {
                    output.publish(|updates| updates.browser_url = Some(url));
                    continue;
                }
                if let crate::app::Action::System(crate::app::action::SystemAction::OpenExternalSearch { target, query }) = action {
                    let identity = search_requests.begin(session.state.library_generation, output);
                    searches.clear();
                    match crate::app::external_search::request(&session.state, target, query) {
                        Ok(request) => {
                            searches.push(async move {
                                (identity, crate::services::external_search::resolve(request.target, request.query).await)
                            });
                        }
                        Err(error) => session.state.set_status(error.to_string()),
                    }
                    continue;
                }
                // Native navigation presents these requests as sheets and full-screen Settings.
                adapter.observe(&action, &mut session.state);
                if let Err(error) = session.dispatch(action).await {
                    output.publish(|updates| updates.error = Some(error.to_string()));
                }
            }
            if search_requests.source != session.state.library_generation {
                search_requests.begin(session.state.library_generation, output);
                searches.clear();
            }
        }
        if !session.shutdown().await { anyhow::bail!("Background work timed out at shutdown"); }
        Ok::<_, anyhow::Error>(())
    }).await
}

#[cfg(test)]
mod search_tests {
    use super::{Mutex, SearchRequests, UpdateMailbox, Updates};
    use crate::services::external_search::{SearchTarget, search_destination};

    #[test]
    fn reverse_completion_and_source_switch_cannot_publish_stale_searches() {
        let output = UpdateMailbox {
            pending: Mutex::new(Updates::default()),
            ready: Box::new(|| {}),
        };
        let mut requests = SearchRequests::default();
        let first = requests.begin(1, &output);
        let second = requests.begin(1, &output);
        let old_album = search_destination(SearchTarget::AppleMusic, "Earlier Album");
        let new_album = search_destination(SearchTarget::AppleMusic, "Later Album");
        requests.publish(second, 1, new_album.clone(), &output);
        requests.publish(first, 1, old_album.clone(), &output);
        assert_eq!(
            output
                .pending
                .lock()
                .unwrap()
                .external_search
                .as_ref()
                .unwrap()
                .web_url,
            new_album.web_url
        );
        requests.begin(2, &output);
        requests.publish(second, 2, old_album, &output);
        assert!(output.pending.lock().unwrap().external_search.is_none());
    }
}
