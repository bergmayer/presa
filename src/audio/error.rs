/// Error type for audio operations.
#[derive(Debug, Clone)]
pub enum AudioError {
    /// No audio device available. The inner string carries the
    /// platform-specific reason (cpal/WASAPI/ALSA message) so the user
    /// sees what actually failed instead of a generic "unavailable".
    NoDevice(String),
    /// Failed to decode audio data.
    DecodeError(String),
    /// Playback error.
    PlaybackError(String),
    /// Seek not supported or failed.
    SeekError(String),
}

impl std::fmt::Display for AudioError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AudioError::NoDevice(msg) if msg.is_empty() => write!(f, "No audio device available"),
            AudioError::NoDevice(msg) => write!(f, "No audio device available: {}", msg),
            AudioError::DecodeError(msg) => write!(f, "Decode error: {}", msg),
            AudioError::PlaybackError(msg) => write!(f, "Playback error: {}", msg),
            AudioError::SeekError(msg) => write!(f, "Seek error: {}", msg),
        }
    }
}

impl std::error::Error for AudioError {}
