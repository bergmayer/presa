//! Shared sampling of cached spectral analysis at the current playback position.
use super::state::VisualizerTab;
use crate::media::SpectrogramData;

/// Whether this playback output supplies the data used by the selected mode.
pub fn available(state: &super::AppState, mode: VisualizerTab) -> bool {
    if state.current_track().is_none() {
        return false;
    }
    match mode {
        VisualizerTab::Waveform => true,
        VisualizerTab::Vectorscope => {
            state.vectorscope_tap.is_some() || !state.vectorscope_buffer.is_empty()
        }
        VisualizerTab::Meters => state.vectorscope_tap.is_some() || state.studio_meters.available,
        VisualizerTab::Spectrum | VisualizerTab::Spectrogram | VisualizerTab::Landscape => {
            state.spectrogram.data().is_some()
                || state.spectrogram.generating()
                || state.sources.media.file().is_some()
                || state.sources.active.navidrome().is_some()
        }
    }
}

pub fn spectral_frames(
    data: &SpectrogramData,
    tab: VisualizerTab,
    position_ms: u64,
) -> Vec<Vec<u8>> {
    let mut frames = Vec::new();
    if data.frame_count == 0 {
        return frames;
    }
    match tab {
        VisualizerTab::Spectrum => {
            frames.push(data.resample_spectrum(data.frame_at_position(position_ms), 96))
        }
        VisualizerTab::Spectrogram => {
            for frame in 0..192 {
                frames.push(data.resample_spectrum(frame * data.frame_count / 192, 64));
            }
        }
        VisualizerTab::Landscape => {
            for row in 0..32 {
                let age = (31 - row) as u64 * 12_000 / 31;
                let bins = if age > position_ms {
                    vec![0; 64]
                } else {
                    data.resample_spectrum(data.frame_at_position(position_ms - age), 64)
                };
                frames.push(bins);
            }
        }
        _ => {}
    }

    frames
}
