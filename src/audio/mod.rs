//! Playback control, decoding, mixing and device output.
mod error;
mod output;
pub mod player;
mod rodio_backend;
mod spool;

pub(crate) fn lock_or_recover<T>(mutex: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

pub use error::AudioError;
pub use player::{AudioEvent, AudioPlayer};
use rodio_backend::RodioBackend;
pub use rodio_backend::SampleTap;

/// Cancellation is requested by the caller before joining. A wedged native
/// decoder/device must not hang stop or process shutdown indefinitely.
fn finish_thread(handle: std::thread::JoinHandle<()>, name: &str, timeout: std::time::Duration) {
    let deadline = std::time::Instant::now() + timeout;
    while !handle.is_finished() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    if !handle.is_finished() {
        tracing::error!("{name} did not stop within {timeout:?}; detaching cancelled worker");
    } else if handle.join().is_err() {
        tracing::error!("{name} panicked while stopping");
    }
}
