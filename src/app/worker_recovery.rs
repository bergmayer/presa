//! Settle the request whose worker failed, preserving other in-flight work.
use super::{Action, AppState, Event, sources::dialogs::Dialog, tasks::WorkerFailure};
use tokio::sync::mpsc;

pub(super) fn apply(
    state: &mut AppState,
    events: &mpsc::Sender<Event>,
    failure: WorkerFailure,
) -> Vec<Action> {
    let message = &failure.message;
    let nav_request =
        state
            .sources
            .nav_tasks
            .iter()
            .find_map(|(&slot, &(request_id, ref lease))| {
                failure.owns(lease).then_some((slot, request_id))
            });
    if let Some((slot, request_id)) = nav_request {
        settle_navigation(state, slot, message);
        return vec![
            super::sources::navidrome::NavAction::Completed {
                generation: state.library_generation,
                request_id,
                slot,
                result: Err(message.clone()),
            }
            .into(),
        ];
    }

    if failure.take(&mut state.sources.listing) {
        state.sources.folder_listing_column = None;
        state.library_loading = false;
        state.library.artists_loading = false;
        state.library.playlists_loading = false;
        if let Some(nav) = &mut state.folder_state {
            nav.loading = false;
        }
        if state.sources.active.navidrome().is_some() {
            super::catalog_loading::failed(state);
        }
        state.set_recoverable_error(
            message.clone(),
            super::state::NotificationTarget::RefreshLibrary,
        );
        return vec![];
    }

    let connection = failure.take(&mut state.sources.nav_connection_task);
    if connection {
        state.library_loading = false;
    }
    let mut form_failed = state
        .popups
        .library_dialog_mut()
        .is_some_and(|form| settle_form(form, &failure, connection));
    if let Some(draft) = &mut state.staged_settings
        && draft
            .dialog
            .as_mut()
            .is_some_and(|form| settle_form(form, &failure, connection))
    {
        draft.progress = super::settings_transfer::Progress::Failed(message.clone());
        form_failed = true;
    }
    if form_failed {
        return vec![];
    }

    if failure.take(&mut state.radio_task) {
        state.station_starting = None;
        state.radio.refill = super::state::RadioRefill::Idle;
    }
    if matches!(&state.sources.media, super::sources::MediaPreparation::Preparing(lease) if failure.owns(lease))
    {
        state.sources.media = super::sources::MediaPreparation::Idle;
        state.playback.status = super::PlayStatus::Stopped;
    }
    if failure.take(&mut state.list_filter.task) {
        state.list_filter.loading = false;
    }
    if failure.take(&mut state.waveform.task) {
        state.waveform.fail(message.clone());
    }
    if failure.take(&mut state.spectrogram.task) {
        state.spectrogram.fail(message.clone());
    }
    failure.take(&mut state.settings_state.cache_task);
    for scan in state.settings_state.cache_scans.values_mut() {
        scan.worker_failed(&failure);
    }
    state
        .library
        .folder_cover_jobs
        .retain(|_, (_, lease)| !failure.owns(lease));
    settle_biographies(state, &failure);
    state.player_sync.worker_failed(&failure);
    let downloads_failed = state.downloads.worker_failed(&failure);
    state.set_error(failure.message);
    if downloads_failed {
        super::downloads::pump(state, events);
        return super::downloads::refresh(state).into_iter().collect();
    }
    vec![]
}

fn settle_form(form: &mut Dialog, failure: &WorkerFailure, connection: bool) -> bool {
    let error = match form {
        Dialog::Navidrome(form) if connection && form.busy => {
            form.busy = false;
            &mut form.error
        }
        Dialog::Webdav(form) => {
            if !failure.take(&mut form.task) {
                return false;
            }
            &mut form.error
        }
        Dialog::AudioMuse(form) => {
            if !failure.take(&mut form.task) {
                return false;
            }
            &mut form.error
        }
        _ => return false,
    };
    *error = Some(failure.message.clone());
    true
}

fn settle_navigation(state: &mut AppState, slot: &str, message: &str) {
    match slot {
        "artwork" => state.artwork.fetch = super::state::ArtworkFetch::Idle,
        "similar" => {
            state.similar.request = super::state::SimilarRequest::Failed {
                message: message.into(),
            }
        }
        "related" => state.related.loading = false,
        "adventure" => {
            if let Some(form) = state.popups.adventure_launcher_mut() {
                form.loading = false;
                form.stage = super::state::JourneyStage::Failed(message.into());
            }
        }
        "artist-browse" => state.artist_nav.loading = false,
        "album-browse" if state.browse_category.is_tag_section() => state.tag_nav.loading = false,
        "album-browse" => state.artist_nav.loading = false,
        "playlist-browse" => state.playlist_nav.loading = false,
        "station-children" => state.station_nav.loading = false,
        "similar-pane" => state.track_pane_similar_loading.clear(),
        "lyrics" => {
            if let Some(panel) = state.popups.lyrics_mut() {
                panel.content = super::lyrics::Content::Failed(message.into());
            }
        }
        "next-waveform" => {
            if let super::sources::NextWaveform::Loading(key) = &state.sources.next_waveform {
                state.sources.next_waveform = super::sources::NextWaveform::Failed(key.clone());
            }
        }
        _ => {}
    }
}

fn settle_biographies(state: &mut AppState, failure: &WorkerFailure) {
    if let Some(panel) = state.popups.artist_bio_mut()
        && failure.take(&mut panel.task)
    {
        panel.document.unavailable = true;
        panel.document.text.clone_from(&failure.message);
    }
    for nav in [
        &mut state.artist_nav,
        &mut state.playlist_nav,
        &mut state.tag_nav,
    ] {
        for column in &mut nav.columns {
            let owner = match &mut column.details {
                Some(super::state::BrowseDetails::Artist(info)) => Some(info),
                _ => column.artist_header.as_mut(),
            };
            if let Some(info) = owner
                && failure.take(&mut info.task)
            {
                info.document.unavailable = true;
                info.document.text.clone_from(&failure.message);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{app::tasks, audio::AudioPlayer};

    #[tokio::test]
    async fn named_failure_uses_the_existing_completion_path() {
        let mut session = super::super::runtime::Session::with_audio(
            Default::default(),
            AudioPlayer::new_without_audio(),
        );
        let context = session.task_context();
        context
            .run(async {
                session.state.playlist_nav.loading = true;
                session.state.artist_nav.loading = true;
                let task = tasks::spawn(async { panic!("fixture playlist failed") });
                let other = tasks::spawn(std::future::pending::<()>());
                session
                    .state
                    .sources
                    .nav_tasks
                    .insert("playlist-browse", (10, tasks::TaskLease::new(&task)));
                session
                    .state
                    .sources
                    .nav_tasks
                    .insert("artist-browse", (11, tasks::TaskLease::new(&other)));
                let event = tokio::time::timeout(
                    std::time::Duration::from_secs(2),
                    session.completions.recv(),
                )
                .await
                .unwrap()
                .unwrap();
                for action in super::super::dispatch::handle_core_event(
                    event,
                    &mut session.state,
                    &session.events,
                ) {
                    session.dispatch(action).await.unwrap();
                }
                assert!(!session.state.playlist_nav.loading);
                assert!(
                    !session
                        .state
                        .sources
                        .nav_tasks
                        .contains_key("playlist-browse")
                );
                assert!(session.state.artist_nav.loading);
                assert_eq!(session.state.sources.nav_tasks["artist-browse"].0, 11);
                assert!(session.state.notifications.last_error.is_some());
            })
            .await;
        assert!(session.shutdown().await);
    }

    #[tokio::test]
    async fn failed_worker_settles_only_its_own_request_and_session_accepts_retry() {
        let mut session = super::super::runtime::Session::with_audio(
            Default::default(),
            AudioPlayer::new_without_audio(),
        );
        let context = session.task_context();
        context
            .run(async {
                let failed = tasks::spawn(async { panic!("fixture worker failed") });
                session.state.list_filter.task = Some(tasks::TaskLease::new(&failed));
                session.state.list_filter.loading = true;
                let other = tasks::spawn(std::future::pending::<()>());
                session.state.settings_state.cache_task = Some(tasks::TaskLease::new(&other));

                let event = tokio::time::timeout(
                    std::time::Duration::from_secs(2),
                    session.completions.recv(),
                )
                .await
                .unwrap()
                .unwrap();
                let Event::WorkerFailed(failure) = event else {
                    panic!("Expected worker failure")
                };
                let replacement =
                    tasks::spawn(async { panic!("replacement fixture worker failed") });
                session.state.list_filter.task = Some(tasks::TaskLease::new(&replacement));
                apply(&mut session.state, &session.events, failure);
                assert!(session.state.list_filter.loading);
                assert!(session.state.settings_state.cache_task.is_some());
                let event = tokio::time::timeout(
                    std::time::Duration::from_secs(2),
                    session.completions.recv(),
                )
                .await
                .unwrap()
                .unwrap();
                for action in super::super::dispatch::handle_core_event(
                    event,
                    &mut session.state,
                    &session.events,
                ) {
                    session.dispatch(action).await.unwrap();
                }
                assert!(!session.state.list_filter.loading);
                assert!(session.state.list_filter.task.is_none());
                assert!(session.state.settings_state.cache_task.is_some());
                session
                    .dispatch(
                        super::super::action::SearchAction::SetListFilterQuery("retry".into())
                            .into(),
                    )
                    .await
                    .unwrap();
                assert!(session.state.list_filter.loading);
                assert!(session.state.notifications.last_error.is_some());
            })
            .await;
        assert!(session.shutdown().await);
    }
}
