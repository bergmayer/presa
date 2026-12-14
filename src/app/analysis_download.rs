//! File-backed input for foreground and prefetched visualizer analysis.
use crate::app::event::{LibraryEventSender, VisualizerEvent};
use crate::media::analysis::AnalysisAudio;
use futures::StreamExt;
use tokio::io::AsyncWriteExt;

/// Bound temporary disk usage for each analysis-only network request.
const MAX_ANALYSIS_AUDIO_BYTES: usize = 512 * 1024 * 1024;
pub(super) const ANALYSIS_DOWNLOAD_TIMEOUT: std::time::Duration =
    std::time::Duration::from_secs(600);

pub(super) async fn prepare_analysis_audio(
    prepared_file: Option<crate::library::MediaFile>,
    stream_url: &str,
    http_client: reqwest::Client,
    timeout: std::time::Duration,
    progress: Option<(&LibraryEventSender, &str)>,
) -> Result<AnalysisAudio, String> {
    if let Some(file) = prepared_file {
        report_analysis_progress(progress, crate::app::state::AnalysisProgress::Decoding).await;
        return Ok(AnalysisAudio::File(file));
    }
    let response = http_client
        .get(stream_url)
        .timeout(timeout)
        .send()
        .await
        .map_err(|e| format!("Analysis request failed: {}", e.without_url()))?;
    crate::util::check_media_response(&response).map_err(|e| e.to_string())?;
    if response
        .content_length()
        .is_some_and(|length| length > MAX_ANALYSIS_AUDIO_BYTES as u64)
    {
        return Err(format!(
            "Audio exceeds analysis limit of {} MiB",
            MAX_ANALYSIS_AUDIO_BYTES / (1024 * 1024)
        ));
    }

    let total = response.content_length();
    report_analysis_progress(
        progress,
        crate::app::state::AnalysisProgress::Downloading { received: 0, total },
    )
    .await;
    let mut reported = std::time::Instant::now();
    let (temporary, output) = crate::util::temporary_media()
        .await
        .map_err(|e| e.to_string())?;
    let mut output = tokio::io::BufWriter::new(output);
    let mut received = 0usize;
    let mut stream = response.bytes_stream();
    while let Some(chunk) = tokio::time::timeout(std::time::Duration::from_secs(20), stream.next())
        .await
        .map_err(|_| "Analysis download stalled for 20 seconds".to_string())?
    {
        let chunk =
            chunk.map_err(|error| format!("Analysis download failed: {}", error.without_url()))?;
        if received == 0 && crate::util::media_document(&chunk) {
            return Err("Invalid analysis audio".into());
        }
        if chunk.len() > MAX_ANALYSIS_AUDIO_BYTES - received {
            return Err(format!(
                "Audio exceeds analysis limit of {} MiB",
                MAX_ANALYSIS_AUDIO_BYTES / (1024 * 1024)
            ));
        }
        output
            .write_all(&chunk)
            .await
            .map_err(|error| error.to_string())?;
        received += chunk.len();
        if reported.elapsed() >= std::time::Duration::from_millis(500) {
            report_analysis_progress(
                progress,
                crate::app::state::AnalysisProgress::Downloading { received, total },
            )
            .await;
            reported = std::time::Instant::now();
        }
    }
    output.flush().await.map_err(|error| error.to_string())?;
    drop(output);
    report_analysis_progress(progress, crate::app::state::AnalysisProgress::Decoding).await;
    Ok(AnalysisAudio::File(crate::library::MediaFile::temporary(
        temporary,
    )))
}

async fn report_analysis_progress(
    target: Option<(&LibraryEventSender, &str)>,
    progress: crate::app::state::AnalysisProgress,
) {
    if let Some((sender, key)) = target {
        let _ = sender
            .send(
                VisualizerEvent::AnalysisProgress {
                    track_key: key.to_owned(),
                    progress,
                }
                .into(),
            )
            .await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncReadExt;

    #[tokio::test]
    async fn large_network_audio_is_spooled_and_removed_after_analysis() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut connection, _) = listener.accept().await.unwrap();
            let mut request = [0; 1024];
            connection.read(&mut request).await.unwrap();
            connection
                .write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n")
                .await
                .unwrap();
            let block = vec![0x5a; 1024 * 1024];
            for _ in 0..129 {
                connection.write_all(&block).await.unwrap();
            }
        });
        let input = prepare_analysis_audio(
            None,
            &format!("http://{address}/song"),
            reqwest::Client::new(),
            ANALYSIS_DOWNLOAD_TIMEOUT,
            None,
        )
        .await
        .unwrap();
        server.await.unwrap();
        let AnalysisAudio::File(file) = input else {
            panic!("expected a temporary file")
        };
        let path = file.path.clone();
        assert_eq!(std::fs::metadata(&path).unwrap().len(), 129 * 1024 * 1024);
        drop(file);
        assert!(!path.exists());
    }

    #[tokio::test]
    async fn rejects_oversized_content_length_before_reading_audio() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut connection, _) = listener.accept().await.unwrap();
            let mut request = [0; 1024];
            connection.read(&mut request).await.unwrap();
            connection
                .write_all(
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
                        MAX_ANALYSIS_AUDIO_BYTES + 1
                    )
                    .as_bytes(),
                )
                .await
                .unwrap();
        });
        let error = prepare_analysis_audio(
            None,
            &format!("http://{address}/song"),
            reqwest::Client::new(),
            ANALYSIS_DOWNLOAD_TIMEOUT,
            None,
        )
        .await
        .unwrap_err();
        server.await.unwrap();
        assert_eq!(error, "Audio exceeds analysis limit of 512 MiB");
    }
}
