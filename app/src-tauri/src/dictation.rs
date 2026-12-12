//! Dictation on Windows. WebView2 has no browser speech recognizer, so the
//! host runs Windows' own (Windows.Media.SpeechRecognition: built in, free, no
//! download) and sends what it hears to the window as `dictation` events.
//! macOS and Linux keep using the browser's recognizer and never call this.

use serde::Serialize;
use std::sync::{mpsc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// One event of a dictation session, tagged with the session the window
/// gave at start, so the tail of a stopped session can't reach the next one.
/// Every window hears every event, so the window picks a random id.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Tagged {
    pub session: u64,
    #[serde(flatten)]
    pub event: DictationEvent,
}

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

/// The one recognizer the host runs: which session holds it, and how to
/// wake that session's thread to stop it.
#[cfg_attr(not(windows), allow(dead_code))]
pub struct Slot {
    held: Mutex<Option<(u64, mpsc::Sender<()>)>>,
    freed: Condvar,
}

#[cfg_attr(not(windows), allow(dead_code))]
impl Slot {
    const fn new() -> Self {
        Slot { held: Mutex::new(None), freed: Condvar::new() }
    }

    /// Take the slot for `session`. A session still holding it is told to
    /// stop and waited for (Windows takes a moment to let go of the mic).
    pub fn claim(&self, session: u64, stop: mpsc::Sender<()>, wait: Duration) -> Result<(), String> {
        let deadline = Instant::now() + wait;
        let mut held = self.held.lock().unwrap_or_else(|e| e.into_inner());
        while let Some((_, old)) = held.as_ref() {
            let _ = old.send(());
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err("busy".into());
            }
            held = self.freed.wait_timeout(held, left).unwrap_or_else(|e| e.into_inner()).0;
        }
        *held = Some((session, stop));
        Ok(())
    }

    /// Stop `session` if it is the one running.
    pub fn stop(&self, session: u64) {
        if let Some((id, tx)) = self.held.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            if *id == session {
                let _ = tx.send(());
            }
        }
    }

    /// The session's thread is done with the recognizer.
    pub fn release(&self, session: u64) {
        let mut held = self.held.lock().unwrap_or_else(|e| e.into_inner());
        if held.as_ref().is_some_and(|(id, _)| *id == session) {
            *held = None;
            self.freed.notify_all();
        }
    }
}

static SLOT: Slot = Slot::new();

/// Take the slot for `session`, then start its thread with `spawn`. If the
/// thread can't start, the slot is given back, or no session could start again.
#[cfg_attr(not(windows), allow(dead_code))]
fn launch(slot: &Slot, session: u64, stop: mpsc::Sender<()>, spawn: impl FnOnce() -> std::io::Result<()>) -> Result<(), String> {
    slot.claim(session, stop, Duration::from_secs(3))?;
    spawn().map_err(|e| {
        slot.release(session);
        e.to_string()
    })
}

#[cfg(windows)]
pub use win::start;

#[cfg(not(windows))]
pub fn start(_app: tauri::AppHandle, _lang: String, _session: u64) -> Result<(), String> {
    Err("dictation here uses the browser's speech recognition".into())
}

pub fn stop(session: u64) {
    SLOT.stop(session)
}

#[cfg(windows)]
mod win {
    use super::{end_error_code, launch, start_error_code, DictationEvent, Tagged, SLOT};
    use std::sync::mpsc;
    use tauri::{AppHandle, Emitter};
    use windows::core::HSTRING;
    use windows::Foundation::TypedEventHandler;
    use windows::Globalization::Language;
    use windows::Media::SpeechRecognition::{
        SpeechContinuousRecognitionCompletedEventArgs, SpeechContinuousRecognitionResultGeneratedEventArgs,
        SpeechContinuousRecognitionSession, SpeechRecognitionHypothesisGeneratedEventArgs, SpeechRecognitionResultStatus,
        SpeechRecognizer,
    };
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

    fn emit(app: &AppHandle, session: u64, event: DictationEvent) {
        let _ = app.emit("dictation", Tagged { session, event });
    }

    /// Frees the slot and ends the session however the thread exits, a panic included.
    struct Done(AppHandle, u64);
    impl Drop for Done {
        fn drop(&mut self) {
            SLOT.release(self.1);
            emit(&self.0, self.1, DictationEvent::End);
        }
    }

    pub fn start(app: AppHandle, lang: String, session: u64) -> Result<(), String> {
        let (tx, rx) = mpsc::channel();
        let done_tx = tx.clone();
        // WinRT wants a COM apartment; a thread of its own keeps that away
        // from Tauri's threads and lets the session block until it's stopped.
        launch(&SLOT, session, tx, || {
            std::thread::Builder::new().name("dictation".into()).spawn(move || {
                let _done = Done(app.clone(), session);
                if let Err(e) = run(&app, session, &lang, done_tx, rx) {
                    emit(&app, session, DictationEvent::Error { code: start_error_code(e.code().0 as u32) });
                }
            })?;
            Ok(())
        })
    }

    fn run(app: &AppHandle, session: u64, lang: &str, done: mpsc::Sender<()>, stop: mpsc::Receiver<()>) -> windows::core::Result<()> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        // The chosen language if Windows has it, else Windows' speech language.
        let rec = Language::CreateLanguage(&HSTRING::from(lang))
            .and_then(|l| SpeechRecognizer::Create(&l))
            .or_else(|_| SpeechRecognizer::new())?;
        let compiled = rec.CompileConstraintsAsync()?.get()?.Status()?;
        if compiled != SpeechRecognitionResultStatus::Success {
            // Most often the speech pack for this language isn't installed.
            emit(app, session, DictationEvent::Error { code: end_error_code(compiled.0).unwrap_or("language-not-supported") });
            return Ok(());
        }

        let a = app.clone();
        rec.HypothesisGenerated(&TypedEventHandler::<SpeechRecognizer, SpeechRecognitionHypothesisGeneratedEventArgs>::new(
            move |_, args| {
                if let Some(args) = args.as_ref() {
                    let text = args.Hypothesis()?.Text()?.to_string();
                    emit(&a, session, DictationEvent::Partial { text });
                }
                Ok(())
            },
        ))?;

        let rec_session = rec.ContinuousRecognitionSession()?;
        let a = app.clone();
        rec_session.ResultGenerated(&TypedEventHandler::<
            SpeechContinuousRecognitionSession,
            SpeechContinuousRecognitionResultGeneratedEventArgs,
        >::new(move |_, args| {
            if let Some(args) = args.as_ref() {
                let text = args.Result()?.Text()?.to_string();
                if !text.is_empty() {
                    emit(&a, session, DictationEvent::Final { text });
                }
            }
            Ok(())
        }))?;
        let a = app.clone();
        rec_session.Completed(&TypedEventHandler::<
            SpeechContinuousRecognitionSession,
            SpeechContinuousRecognitionCompletedEventArgs,
        >::new(move |_, args| {
            if let Some(code) = args.as_ref().and_then(|a| a.Status().ok()).and_then(|s| end_error_code(s.0)) {
                emit(&a, session, DictationEvent::Error { code });
            }
            let _ = done.send(());
            Ok(())
        }))?;

        rec_session.StartAsync()?.get()?;
        let _ = stop.recv();
        let _ = rec_session.StopAsync().and_then(|op| op.get());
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
        let j = |event: DictationEvent| serde_json::to_string(&Tagged { session: 7, event }).unwrap();
        assert_eq!(j(DictationEvent::Partial { text: "hel".into() }), r#"{"session":7,"kind":"partial","text":"hel"}"#);
        assert_eq!(j(DictationEvent::Final { text: "hello".into() }), r#"{"session":7,"kind":"final","text":"hello"}"#);
        assert_eq!(j(DictationEvent::Error { code: "not-allowed" }), r#"{"session":7,"kind":"error","code":"not-allowed"}"#);
        assert_eq!(j(DictationEvent::End), r#"{"session":7,"kind":"end"}"#);
    }

    #[test]
    fn a_new_session_waits_for_the_stopping_one_to_let_go() {
        let slot = std::sync::Arc::new(Slot::new());
        let (tx1, rx1) = mpsc::channel();
        slot.claim(1, tx1, Duration::ZERO).unwrap();
        // Session 1's thread: stops when told, takes a moment, then lets go.
        let s = slot.clone();
        let t = std::thread::spawn(move || {
            rx1.recv().unwrap();
            std::thread::sleep(Duration::from_millis(50));
            s.release(1);
        });
        let (tx2, _rx2) = mpsc::channel();
        assert_eq!(slot.claim(2, tx2, Duration::from_secs(2)), Ok(()));
        t.join().unwrap();
        // Session 1's late release doesn't free session 2's slot.
        slot.release(1);
        let (tx3, _rx3) = mpsc::channel();
        assert_eq!(slot.claim(3, tx3, Duration::ZERO), Err("busy".into()));
    }

    #[test]
    fn a_thread_that_cannot_start_gives_the_slot_back() {
        let slot = Slot::new();
        let (tx, _rx) = mpsc::channel();
        let failed = launch(&slot, 8, tx, || Err(std::io::Error::other("out of threads")));
        assert_eq!(failed, Err("out of threads".into()));
        let (tx, _rx) = mpsc::channel();
        assert_eq!(slot.claim(9, tx, Duration::ZERO), Ok(()), "the slot is free again");
    }

    #[test]
    fn stop_reaches_only_the_session_it_names() {
        let slot = Slot::new();
        let (tx, rx) = mpsc::channel();
        slot.claim(5, tx, Duration::ZERO).unwrap();
        slot.stop(4);
        assert!(rx.try_recv().is_err(), "an old window session can't stop the new one");
        slot.stop(5);
        assert!(rx.try_recv().is_ok());
    }
}
