//! Offline speech to text with whisper.cpp. The model is downloaded once, on
//! first use, and checked against its published hash; audio never leaves the
//! computer. Model choice follows Yogurt's catalog (MIT, Copyright (c) 2026 Frigade).

use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Whisper small, 5-bit: good enough for meetings in most languages and quick on a laptop CPU.
pub const MODEL_FILE: &str = "ggml-small-q5_1.bin";
pub const MODEL_URL: &str =
    "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-small-q5_1.bin";
pub const MODEL_SHA256: &str = "ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb";
pub const MODEL_BYTES: u64 = 190_085_487;

/// Tests and the end-to-end suite set this to skip the model: every track with
/// sound in it "says" this text.
const FAKE_ENV: &str = "ZWORK_FAKE_TRANSCRIPT";

#[derive(Debug, Clone, PartialEq)]
pub struct Segment {
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: String,
}

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct Download {
    pub active: bool,
    pub done: u64,
    pub total: u64,
    pub error: Option<String>,
}

static DOWNLOAD: Mutex<Option<Download>> = Mutex::new(None);

pub fn model_path() -> PathBuf {
    crate::paths::home_dir().join("models").join(MODEL_FILE)
}

pub fn fake() -> Option<String> {
    std::env::var(FAKE_ENV).ok().filter(|s| !s.trim().is_empty())
}

pub fn ready() -> bool {
    fake().is_some() || model_path().is_file()
}

pub fn download_state() -> Download {
    DOWNLOAD.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default()
}

fn set_download(d: Download) {
    *DOWNLOAD.lock().unwrap_or_else(|e| e.into_inner()) = Some(d);
}

/// Start the download in the background unless the model is here or on its way.
pub fn ensure_download() {
    {
        let mut slot = DOWNLOAD.lock().unwrap_or_else(|e| e.into_inner());
        if ready() || slot.as_ref().is_some_and(|d| d.active) {
            return;
        }
        *slot = Some(Download { active: true, total: MODEL_BYTES, ..Default::default() });
    }
    tokio::spawn(async {
        let result = download().await;
        let mut d = download_state();
        d.active = false;
        d.error = result.err();
        if let Some(e) = &d.error {
            tracing::warn!("meeting transcription model download failed: {e}");
        }
        set_download(d);
    });
}

/// Wait for the model, starting the download if needed.
pub async fn wait_for_model() -> Result<(), String> {
    ensure_download();
    loop {
        if ready() {
            return Ok(());
        }
        let d = download_state();
        if !d.active {
            return Err(d.error.unwrap_or_else(|| "The transcription model isn't downloaded.".into()));
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

async fn download() -> Result<(), String> {
    use tokio::io::AsyncWriteExt;
    let dest = model_path();
    let dir = dest.parent().ok_or("no models folder")?.to_path_buf();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let http = reqwest::Client::builder()
        .user_agent(concat!("zWork/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| e.to_string())?;
    let mut resp = http.get(MODEL_URL).send().await.map_err(|e| format!("Couldn't download the model: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Couldn't download the model (HTTP {}).", resp.status().as_u16()));
    }
    let part = dir.join(format!("{MODEL_FILE}.part"));
    let mut file = tokio::fs::File::create(&part).await.map_err(|e| e.to_string())?;
    let mut hasher = Sha256::new();
    let mut done = 0u64;
    loop {
        let chunk = match tokio::time::timeout(Duration::from_secs(60), resp.chunk()).await {
            Ok(Ok(Some(c))) => c,
            Ok(Ok(None)) => break,
            Ok(Err(e)) => return Err(format!("The download stopped: {e}")),
            Err(_) => return Err("The download stalled. Check the internet connection and try again.".into()),
        };
        hasher.update(&chunk);
        file.write_all(&chunk).await.map_err(|e| e.to_string())?;
        done += chunk.len() as u64;
        set_download(Download { active: true, done, total: MODEL_BYTES, error: None });
    }
    file.flush().await.map_err(|e| e.to_string())?;
    drop(file);
    let actual: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if actual != MODEL_SHA256 {
        let _ = std::fs::remove_file(&part);
        return Err("The downloaded model was damaged. Try again.".into());
    }
    std::fs::rename(&part, &dest).map_err(|e| e.to_string())
}

/// How to listen. Meetings use the default: any language, long audio.
#[derive(Debug, Clone, Default)]
pub struct Hints {
    /// Two-letter language code; `None` lets whisper guess (slower and shakier on short clips).
    pub language: Option<String>,
    /// Words to spell the person's way (names, jargon), given to whisper as its prompt.
    pub vocabulary: Option<String>,
    /// A short dictation: one pass, no carry-over between windows.
    pub short: bool,
}

/// Speech in 16 kHz mono samples, with timings. Blocking: run it off the async threads.
pub fn transcribe(samples: &[f32], on_progress: impl FnMut(i32) + 'static) -> Result<Vec<Segment>, String> {
    transcribe_with(samples, &Hints::default(), on_progress)
}

pub fn transcribe_with(samples: &[f32], hints: &Hints, on_progress: impl FnMut(i32) + 'static) -> Result<Vec<Segment>, String> {
    // under half a second of near silence: nothing to hear (Whisper invents words on silence)
    if samples.len() < 8_000 || samples.iter().all(|s| s.abs() < 0.001) {
        return Ok(Vec::new());
    }
    if let Some(text) = fake() {
        let end_ms = samples.len() as i64 * 1000 / super::wav::RATE as i64;
        return Ok(vec![Segment { start_ms: 0, end_ms, text }]);
    }
    let segments = run_whisper(samples, hints, on_progress)?;
    Ok(segments.into_iter().filter(|s| !(is_silence_guess(&s.text) && quiet(samples, s))).collect())
}

/// Whisper's stock lines for silence, learned from video subtitles. From
/// Yogurt's asr/hallucination.ts (FrigadeHQ/yogurt, MIT).
const GUESSES: &[&str] = &[
    "you", "thank you", "thank you very much", "thanks", "thanks for watching", "thank you for watching",
    "thanks for watching bye", "thank you bye", "bye", "bye bye", "please subscribe", "like and subscribe",
    "for more information visit www fema org", "subtitles by the amara org community",
    "untertitel der amara org community", "sous titres réalisés para la communauté d amara org",
    "sous titres réalisés par la communauté d amara org", "ご視聴ありがとうございました", "продолжение следует",
    "gracias", "muchas gracias", "gracias por ver el video", "gracias por ver el vídeo", "gracias por ver",
    "suscríbete", "suscríbete al canal", "subtítulos realizados por la comunidad de amara org",
];

/// Lower-case words, as Yogurt's `tokens` (without its per-character split for Chinese and Japanese).
fn tokens(text: &str) -> String {
    text.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

fn is_silence_guess(text: &str) -> bool {
    let t = tokens(text);
    GUESSES.iter().any(|g| tokens(g) == t)
}

/// The segment's audio is not clearly speech: people do say "thank you", so a
/// stock line only goes when the sound under it was quiet.
fn quiet(samples: &[f32], seg: &Segment) -> bool {
    let at = |ms: i64| ((ms.max(0) as usize) * super::wav::RATE as usize / 1000).min(samples.len());
    let part = &samples[at(seg.start_ms)..at(seg.end_ms)];
    if part.is_empty() {
        return true;
    }
    let rms = (part.iter().map(|x| x * x).sum::<f32>() / part.len() as f32).sqrt();
    rms < 0.01
}

#[cfg(feature = "whisper")]
/// The loaded model, kept between runs: loading takes about a second, which a
/// dictation shouldn't pay each time (Hex keeps its model warm the same way).
static CONTEXT: Mutex<Option<Arc<whisper_rs::WhisperContext>>> = Mutex::new(None);

/// Load the model now, if it's downloaded, so the next transcription starts at once.
/// Blocking: run it off the async threads.
#[cfg(feature = "whisper")]
pub fn warm() -> Result<Arc<whisper_rs::WhisperContext>, String> {
    use whisper_rs::{WhisperContext, WhisperContextParameters};
    let mut slot = CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(ctx) = slot.as_ref() {
        return Ok(ctx.clone());
    }
    // keeps whisper.cpp's chatter off stdout; safe to call every time
    whisper_rs::install_logging_hooks();
    let ctx = WhisperContext::new_with_params(model_path(), WhisperContextParameters::default())
        .map(Arc::new)
        .map_err(|e| format!("Couldn't load the transcription model: {e}"))?;
    *slot = Some(ctx.clone());
    Ok(ctx)
}

#[cfg(feature = "whisper")]
fn run_whisper(samples: &[f32], hints: &Hints, on_progress: impl FnMut(i32) + 'static) -> Result<Vec<Segment>, String> {
    use whisper_rs::{FullParams, SamplingStrategy};
    let ctx = warm()?;
    let mut state = ctx.create_state().map_err(|e| e.to_string())?;
    let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
    params.set_language(Some(hints.language.as_deref().unwrap_or("auto")));
    if let Some(words) = hints.vocabulary.as_deref().filter(|w| !w.trim().is_empty()) {
        params.set_initial_prompt(words);
    }
    if hints.short {
        params.set_no_context(true);
        params.set_suppress_nst(true);
    }
    params.set_print_progress(false);
    params.set_print_realtime(false);
    params.set_print_special(false);
    params.set_print_timestamps(false);
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(1, 8);
    params.set_n_threads(threads as i32);
    params.set_progress_callback_safe(on_progress);
    state.full(params, samples).map_err(|e| format!("Transcription failed: {e}"))?;
    Ok(state
        .as_iter()
        .filter_map(|seg| {
            let text = seg.to_str_lossy().ok()?.trim().to_string();
            // whisper's markers for no speech: [BLANK_AUDIO], (music) and the like
            let bracketed = (text.starts_with('[') && text.ends_with(']')) || (text.starts_with('(') && text.ends_with(')'));
            (!text.is_empty() && !bracketed).then(|| Segment {
                start_ms: seg.start_timestamp() * 10,
                end_ms: seg.end_timestamp() * 10,
                text,
            })
        })
        .collect())
}

#[cfg(not(feature = "whisper"))]
const NO_WHISPER: &str =
    "This build was compiled without offline speech-to-text. Rebuild with `--features whisper` (needs LLVM/libclang).";

#[cfg(not(feature = "whisper"))]
pub fn warm() -> Result<(), String> {
    Err(NO_WHISPER.to_string())
}

#[cfg(not(feature = "whisper"))]
fn run_whisper(_samples: &[f32], _hints: &Hints, _on_progress: impl FnMut(i32) + 'static) -> Result<Vec<Segment>, String> {
    Err(NO_WHISPER.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stock_lines_go_only_over_quiet_audio() {
        let seg = Segment { start_ms: 0, end_ms: 1000, text: "Thank you.".into() };
        assert!(is_silence_guess(&seg.text));
        assert!(!is_silence_guess("Thank you for the numbers"));
        assert!(quiet(&vec![0.001; 16_000], &seg));
        let loud: Vec<f32> = (0..16_000).map(|i| (i as f32 * 0.05).sin() * 0.3).collect();
        assert!(!quiet(&loud, &seg));
    }
}
