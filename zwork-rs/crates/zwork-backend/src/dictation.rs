//! Dictation into the message box, on this computer: the app records while the
//! mic button is held (or until it's tapped again), then sends the clip here and
//! gets text back. Same whisper.cpp model as meetings, so one download serves both.

use crate::meetings::whisper;
use axum::{body::Bytes, extract::Query, http::StatusCode, response::IntoResponse, Json};
use serde::Deserialize;
use serde_json::json;

/// Model state for the mic button: ready, or how far the shared download has got.
pub async fn status_handler() -> impl IntoResponse {
    Json(json!({ "ready": whisper::ready(), "bytes": whisper::MODEL_BYTES, "download": whisper::download_state() }))
}

/// Called as recording starts: fetch the model if it's missing, and load it into
/// memory meanwhile so the words come back as soon as the person stops.
pub async fn warm_handler() -> impl IntoResponse {
    whisper::ensure_download();
    if whisper::ready() && whisper::fake().is_none() {
        tokio::task::spawn_blocking(|| {
            if let Err(e) = whisper::warm() {
                tracing::warn!("dictation warm-up failed: {e}");
            }
        });
    }
    Json(json!({ "ok": true, "ready": whisper::ready() }))
}

#[derive(Deserialize)]
pub struct TranscribeQuery {
    /// "en", "de"... ; empty lets whisper guess
    #[serde(default)]
    lang: String,
    /// the person's own spellings (names, jargon), comma separated
    #[serde(default)]
    words: String,
}

/// The clip: 16 kHz mono 16-bit little-endian samples.
pub async fn transcribe_handler(Query(q): Query<TranscribeQuery>, body: Bytes) -> impl IntoResponse {
    if !whisper::ready() {
        whisper::ensure_download();
        return (StatusCode::CONFLICT, Json(json!({ "ok": false, "error": "The speech model is still downloading." })));
    }
    let samples = pcm16_to_f32(&body);
    let hints = whisper::Hints {
        language: language(&q.lang),
        vocabulary: Some(q.words.trim().to_string()).filter(|w| !w.is_empty()),
        short: true,
    };
    let result = tokio::task::spawn_blocking(move || whisper::transcribe_with(&samples, &hints, |_| {}))
        .await
        .map_err(|e| e.to_string())
        .and_then(|r| r);
    match result {
        Ok(segments) => {
            let text = segments.iter().map(|s| s.text.trim()).filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" ");
            (StatusCode::OK, Json(json!({ "ok": true, "text": text })))
        }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "ok": false, "error": e }))),
    }
}

/// "en-US" → "en". Whisper only knows two-letter codes; anything else means "guess".
fn language(tag: &str) -> Option<String> {
    let code = tag.split(['-', '_']).next().unwrap_or("").to_ascii_lowercase();
    (code.len() == 2 && code.chars().all(|c| c.is_ascii_lowercase())).then_some(code)
}

fn pcm16_to_f32(bytes: &[u8]) -> Vec<f32> {
    bytes.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_tags_become_whisper_codes() {
        assert_eq!(language("en-US").as_deref(), Some("en"));
        assert_eq!(language("pt_BR").as_deref(), Some("pt"));
        assert_eq!(language("de").as_deref(), Some("de"));
        assert_eq!(language(""), None);
        assert_eq!(language("auto"), None);
    }

    #[test]
    fn samples_are_read_little_endian() {
        assert_eq!(pcm16_to_f32(&[0x00, 0x40, 0x00, 0xc0, 0x7]), vec![0.5, -0.5]);
    }
}
