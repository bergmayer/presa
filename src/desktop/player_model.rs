//! Immutable playback presentation and cached visualizer projections.
use crate::app::state::View;
#[derive(Clone, Default)]
pub struct Player {
    pub active: bool,
    pub favorite: Option<bool>,
    pub media_id: u64,
    pub similar_available: bool,
    pub similar: Option<std::sync::Arc<Result<Vec<crate::library::models::Track>, String>>>,
    pub lyrics_available: bool,
    pub fullscreen: bool,
    pub viewer: crate::app::state::DesktopFullscreenView,
    pub repeat: crate::app::state::RepeatMode,
    pub mode: usize,
    pub track: Option<crate::library::models::Track>,
    pub artwork: Option<std::sync::Arc<Vec<u8>>>,
    pub waveform: Vec<f32>,
    pub spectra: Vec<Vec<u8>>,
    pub xy: Vec<(f32, f32)>,
    pub meters: crate::app::meters::StudioMeters,
    pub message: String,
    pub artist_label: String,
    pub station: String,
}
#[derive(Default)]
pub struct Projection {
    meters: super::meters::Display,
    artwork: Option<std::sync::Arc<Vec<u8>>>,
}
pub fn project(state: &crate::app::AppState, projection: &mut Projection) -> Player {
    let viewer = state.desktop_player_fullscreen;
    let active = matches!(state.view, View::Queue | View::NowPlaying) || viewer.is_open();
    let mode = if viewer.is_artwork() {
        0
    } else {
        state.visualizer_tab as usize + 1
    };
    let artwork = state.current_artwork_bytes();
    if projection.artwork.as_deref().map(Vec::as_slice) != artwork {
        projection.artwork = artwork.map(|bytes| std::sync::Arc::new(bytes.to_vec()));
    }
    let mut model = Player {
        active,
        media_id: state.playback.preparation_id,
        similar_available: crate::app::sources::navidrome::recommendations::available(state)
            && !state.downloads.is_offline(),
        favorite: state
            .current_track()
            .filter(|_| {
                !state.downloads.is_offline()
                    && !state.sources.nav_tasks.contains_key("metadata-write")
            })
            .and_then(|t| {
                crate::app::sources::navidrome::commands::favorite_status(
                    state,
                    &crate::app::sources::navidrome::commands::FavoriteItem::Track(
                        t.rating_key.clone(),
                    ),
                )
            }),
        lyrics_available: crate::app::lyrics::available(state),
        fullscreen: viewer.is_open(),
        viewer,
        repeat: state.queue.repeat,
        mode,
        track: state.current_track().cloned(),
        artist_label: state
            .current_track()
            .map(|track| state.library.compilations.artist_label(track).into_owned())
            .unwrap_or_default(),
        artwork: projection.artwork.clone(),
        station: state
            .station_starting
            .as_ref()
            .map(|s| format!("Loading {}…", s.title))
            .or_else(|| state.radio.active_station.as_ref().map(|s| s.title.clone()))
            .unwrap_or_default(),
        ..Default::default()
    };
    if !active && !state.desktop_player_visible && !state.desktop_visualizer_window {
        return model;
    }
    model.meters = projection.meters.update(
        &state.studio_meters,
        state.playback.request_id,
        state.playback.status == crate::app::PlayStatus::Playing,
        std::time::Instant::now(),
    );
    match mode {
        1 => {
            model.waveform = state
                .waveform
                .data()
                .map(|d| d.resample(800))
                .unwrap_or_default();
            model.message = state.waveform.error().cloned().unwrap_or_default();
            if state.waveform.generating() {
                model.message = state
                    .waveform
                    .progress()
                    .map(|p| p.message())
                    .unwrap_or_else(|| "Preparing waveform…".into());
            }
        }
        2..=3 | 5 => {
            if let Some(data) = state.spectrogram.data().filter(|d| d.frame_count > 0) {
                model.spectra = crate::app::visualization::spectral_frames(
                    data,
                    state.visualizer_tab,
                    state.playback.position_ms,
                );
            } else {
                model.message = state.spectrogram.error().cloned().unwrap_or_else(|| {
                    if state.spectrogram.generating() {
                        state
                            .spectrogram
                            .progress()
                            .map(|p| p.message())
                            .unwrap_or_else(|| "Preparing spectral data…".into())
                    } else {
                        String::new()
                    }
                });
            }
        }
        4 => {
            model.xy = state
                .vectorscope_buffer
                .iter()
                .step_by(4)
                .copied()
                .filter(|(l, r)| l.is_finite() && r.is_finite())
                .collect();
            if model.xy.is_empty() {
                model.message = if state.playback.status == crate::app::PlayStatus::Stopped {
                    ""
                } else {
                    "Live PCM is unavailable on this output."
                }
                .into();
            }
        }
        6 if !model.meters.available => {
            model.message = if state.playback.status == crate::app::PlayStatus::Stopped {
                ""
            } else {
                "Live PCM meters are unavailable on this output."
            }
            .into();
        }
        _ => {}
    }
    model
}
#[cfg(test)]
mod projection_tests {
    use super::{Projection, project};

    #[test]
    fn idle_visualizers_have_no_placeholder_prompt() {
        let mut state = crate::app::AppState::new();
        state.desktop_player_visible = true;
        let mut cache = Projection::default();
        for tab in crate::app::state::VisualizerTab::ALL {
            state.visualizer_tab = tab;
            assert!(project(&state, &mut cache).message.is_empty(), "{tab:?}");
        }
    }
}
