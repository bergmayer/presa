//! Utility functions.

pub(crate) mod column_heading;
pub mod help_text;
mod lockfile;
mod logging;
mod panic_guard;
pub mod paths;
mod secret;
#[cfg(feature = "terminal-ui")]
mod terminal;
mod text;

pub use lockfile::{LockError, ProcessLock};
pub use logging::{activity_error, activity_history_text, setup_logging};
pub(crate) use panic_guard::catch_expected_panic;
pub use secret::SecretString;
#[cfg(feature = "terminal-ui")]
pub use terminal::{
    AppTerminal, TerminalSession, install_panic_hook, restore_terminal, setup_terminal,
};
pub use text::{
    force_text_presentation, format_bytes, format_duration, pad_right, sanitize_display_text,
    truncate_middle, truncate_str, truncate_to_boundary,
};
pub(crate) mod private_file;
pub(crate) mod serde_helpers;

pub mod server_url;

pub(crate) fn check_media_response(response: &reqwest::Response) -> anyhow::Result<()> {
    anyhow::ensure!(
        response.status() == reqwest::StatusCode::OK,
        "Audio transfer returned HTTP {}",
        response.status()
    );
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    anyhow::ensure!(
        !matches!(
            content_type.as_str(),
            "application/json"
                | "text/json"
                | "application/xml"
                | "text/xml"
                | "text/html"
                | "application/xhtml+xml"
        ),
        "The server returned a document instead of audio"
    );
    Ok(())
}

pub(crate) async fn temporary_media() -> std::io::Result<(tempfile::NamedTempFile, tokio::fs::File)>
{
    tokio::task::spawn_blocking(|| {
        let temporary = tempfile::NamedTempFile::new()?;
        let file = tokio::fs::File::from_std(temporary.reopen()?);
        Ok((temporary, file))
    })
    .await
    .map_err(std::io::Error::other)?
}

pub(crate) fn media_document(data: &[u8]) -> bool {
    let prefix = data[..data.len().min(256)].trim_ascii_start();
    prefix.starts_with(b"{")
        || prefix.starts_with(b"<?xml")
        || prefix.starts_with(b"<subsonic-response")
        || [b"<!doctype html".as_slice(), b"<html", b"<head"]
            .iter()
            .any(|tag| {
                prefix
                    .get(..tag.len())
                    .is_some_and(|s| s.eq_ignore_ascii_case(tag))
            })
}
