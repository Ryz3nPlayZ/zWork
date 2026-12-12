//! Dictation on Windows. WebView2 has no browser speech recognizer, so the
//! host runs Windows' own (Windows.Media.SpeechRecognition: built in, free, no
//! download) and sends what it hears to the window as `dictation` events.
//! macOS and Linux keep using the browser's recognizer and never call this.

use serde::Serialize;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum DictationEvent {
    /// Words still being heard; the next partial or final replaces them.
    Partial { text: String },
    /// A finished phrase.
    Final { text: String },
    /// The browser recognizer's error codes, so the window handles both alike.
    Error { code: &'static str },
    /// The session is over (stopped, silence, or an error).
    End,
}

/// Why starting the session failed (its HRESULT), as a browser error code.
pub fn start_error_code(hresult: u32) -> &'static str {
    match hresult {
        0x8004_5509 => "service-not-allowed", // "Online speech recognition" is off
        0x8007_0005 => "not-allowed",         // microphone access denied
        _ => "audio-capture",
    }
}

/// How a session ended (SpeechRecognitionResultStatus), as a browser error
/// code; `None` for an ordinary end (stopped, silence, timeout).
pub fn end_error_code(status: i32) -> Option<&'static str> {
    match status {
        1 => Some("language-not-supported"), // TopicLanguageNotSupported
        9 => Some("network"),                // NetworkFailure
        10 => Some("not-allowed"),           // MicrophoneUnavailable
        _ => None,
    }
}

#[cfg(windows)]
pub use win::{start, stop};

#[cfg(not(windows))]
pub fn start(_app: tauri::AppHandle, _lang: String) -> Result<(), String> {
    Err("dictation here uses the browser's speech recognition".into())
}

#[cfg(not(windows))]
pub fn stop() {}

#[cfg(windows)]
mod win {
    use super::{end_error_code, start_error_code, DictationEvent};
    use std::sync::{mpsc, Mutex};
    use tauri::{AppHandle, Emitter};
    use windows::core::HSTRING;
    use windows::Foundation::TypedEventHandler;
    use windows::Globalization::Language;
    use windows::Media::SpeechRecognition::{
        SpeechContinuousRecognitionCompletedEventArgs, SpeechContinuousRecognitionResultGeneratedEventArgs,
        SpeechContinuousRecognitionSession, SpeechRecognitionHypothesisGeneratedEventArgs, SpeechRecognizer,
    };
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

    /// Wakes the running session's thread to stop it; `None` when idle.
    static STOP: Mutex<Option<mpsc::Sender<()>>> = Mutex::new(None);

    fn emit(app: &AppHandle, e: DictationEvent) {
        let _ = app.emit("dictation", e);
    }

    pub fn start(app: AppHandle, lang: String) -> Result<(), String> {
        let mut slot = STOP.lock().map_err(|e| e.to_string())?;
        if slot.is_some() {
            return Ok(());
        }
        let (tx, rx) = mpsc::channel();
        *slot = Some(tx.clone());
        drop(slot);
        // WinRT wants a COM apartment; a thread of its own keeps that away
        // from Tauri's threads and lets the session block until it's stopped.
        std::thread::spawn(move || {
            if let Err(e) = run(&app, &lang, tx, rx) {
                emit(&app, DictationEvent::Error { code: start_error_code(e.code().0 as u32) });
            }
            if let Ok(mut slot) = STOP.lock() {
                slot.take();
            }
            emit(&app, DictationEvent::End);
        });
        Ok(())
    }

    pub fn stop() {
        if let Some(tx) = STOP.lock().ok().and_then(|s| s.clone()) {
            let _ = tx.send(());
        }
    }

    fn run(app: &AppHandle, lang: &str, done: mpsc::Sender<()>, stop: mpsc::Receiver<()>) -> windows::core::Result<()> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        // The chosen language if Windows has it, else Windows' speech language.
        let rec = Language::CreateLanguage(&HSTRING::from(lang))
            .and_then(|l| SpeechRecognizer::Create(&l))
            .or_else(|_| SpeechRecognizer::new())?;
        rec.CompileConstraintsAsync()?.get()?;

        let a = app.clone();
        rec.HypothesisGenerated(&TypedEventHandler::<SpeechRecognizer, SpeechRecognitionHypothesisGeneratedEventArgs>::new(
            move |_, args| {
                if let Some(args) = args.as_ref() {
                    let text = args.Hypothesis()?.Text()?.to_string();
                    emit(&a, DictationEvent::Partial { text });
                }
                Ok(())
            },
        ))?;

        let session = rec.ContinuousRecognitionSession()?;
        let a = app.clone();
        session.ResultGenerated(&TypedEventHandler::<
            SpeechContinuousRecognitionSession,
            SpeechContinuousRecognitionResultGeneratedEventArgs,
        >::new(move |_, args| {
            if let Some(args) = args.as_ref() {
                let text = args.Result()?.Text()?.to_string();
                if !text.is_empty() {
                    emit(&a, DictationEvent::Final { text });
                }
            }
            Ok(())
        }))?;
        let a = app.clone();
        session.Completed(&TypedEventHandler::<
            SpeechContinuousRecognitionSession,
            SpeechContinuousRecognitionCompletedEventArgs,
        >::new(move |_, args| {
            if let Some(code) = args.as_ref().and_then(|a| a.Status().ok()).and_then(|s| end_error_code(s.0)) {
                emit(&a, DictationEvent::Error { code });
            }
            let _ = done.send(());
            Ok(())
        }))?;

        session.StartAsync()?.get()?;
        let _ = stop.recv();
        let _ = session.StopAsync().and_then(|op| op.get());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_failures_map_to_the_hints_the_window_shows() {
        assert_eq!(start_error_code(0x8004_5509), "service-not-allowed");
        assert_eq!(start_error_code(0x8007_0005), "not-allowed");
        assert_eq!(start_error_code(0x8000_4005), "audio-capture");
        assert_eq!(end_error_code(10), Some("not-allowed"));
        assert_eq!(end_error_code(9), Some("network"));
        assert_eq!(end_error_code(0), None, "stopped");
        assert_eq!(end_error_code(7), None, "silence timeout");
    }

    #[test]
    fn events_reach_the_window_in_the_shape_it_reads() {
        let j = |e: DictationEvent| serde_json::to_string(&e).unwrap();
        assert_eq!(j(DictationEvent::Partial { text: "hel".into() }), r#"{"kind":"partial","text":"hel"}"#);
        assert_eq!(j(DictationEvent::Final { text: "hello".into() }), r#"{"kind":"final","text":"hello"}"#);
        assert_eq!(j(DictationEvent::Error { code: "not-allowed" }), r#"{"kind":"error","code":"not-allowed"}"#);
        assert_eq!(j(DictationEvent::End), r#"{"kind":"end"}"#);
    }
}
