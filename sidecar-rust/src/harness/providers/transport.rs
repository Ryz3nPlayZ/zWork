//! Shared HTTP + SSE transport for every wire adapter.
//!
//! Each adapter owns only its protocol: request body, headers, and the
//! event → block state machine. Opening the request (with pi's retry policy),
//! framing the byte stream into SSE `data:` payloads, honouring the abort
//! signal, and emitting the terminal `Done` / `Error` event are identical
//! across protocols and live here.

use crate::http_body::CappedBody;
use std::collections::{BTreeMap, VecDeque};
use std::pin::Pin;
use std::time::{Duration, Instant};

use futures_util::{Stream, StreamExt};
use serde_json::Value;
use tokio::sync::mpsc;

use crate::harness::retry::{retry_provider_request, ProviderError};
use crate::harness::sse::SseDecoder;
use crate::harness::types::{AbortSignal, AssistantMessage, AssistantMessageEvent, Model, StopReason, StreamOptions};

pub const USER_AGENT: &str = concat!("zwork/", env!("CARGO_PKG_VERSION"));

pub type Tx = mpsc::Sender<AssistantMessageEvent>;

pub async fn push(tx: &Tx, ev: AssistantMessageEvent) {
    let _ = tx.send(ev).await;
}

/// Fail fast when neither an API key nor an auth-ish header is present.
pub fn require_api_key(model: &Model, options: &StreamOptions, auth_headers: &[&str]) -> Result<String, ProviderError> {
    let key = options.api_key.clone().unwrap_or_default();
    let has_auth = options
        .headers
        .keys()
        .any(|k| auth_headers.iter().any(|h| k.eq_ignore_ascii_case(h)));
    if key.is_empty() && !has_auth {
        return Err(ProviderError::new(None, format!("No API key for provider: {}", model.provider)));
    }
    Ok(key)
}

/// Model headers, then per-call option headers (last wins), lower-cased.
pub fn merge_headers(base: BTreeMap<String, String>, model: &Model, options: &StreamOptions) -> BTreeMap<String, String> {
    let mut h = base;
    for (k, v) in model.headers.iter().flatten().chain(options.headers.iter()) {
        h.insert(k.to_lowercase(), v.clone());
    }
    h
}

/// How long an AI service may stay quiet before the reply counts as broken.
/// The error reads as a timeout, so the usual retry picks the reply up again.
#[derive(Clone, Copy)]
pub struct Patience {
    /// From sending the request to the first word of the answer.
    pub first: Duration,
    /// Between two pieces of the answer. Some services send a long tool call in
    /// one piece, so this is minutes, not seconds.
    pub quiet: Duration,
    /// The same, for a service that only sends "still here" signals.
    pub only_pings: Duration,
}

impl Patience {
    /// Models on this computer may load and read a long chat before they answer.
    pub fn for_endpoint(endpoint: &str) -> Self {
        let host = reqwest::Url::parse(endpoint).ok().and_then(|u| u.host_str().map(str::to_string)).unwrap_or_default();
        let local = matches!(host.as_str(), "localhost" | "127.0.0.1" | "[::1]" | "0.0.0.0");
        // Test builds can make a "minute" shorter to see a stall end.
        let minute = std::env::var("ZWORK_TEST_STALL_MINUTE_MS").ok().filter(|_| cfg!(debug_assertions)).and_then(|v| v.parse().ok());
        let minute = Duration::from_millis(minute.unwrap_or(60_000));
        let m = |mins: u32| minute * mins;
        if local {
            Self { first: m(20), quiet: m(10), only_pings: m(20) }
        } else {
            Self { first: m(5), quiet: m(3), only_pings: m(10) }
        }
    }
}

fn went_quiet() -> ProviderError {
    ProviderError::new(None, "stream read error: timed out, the AI service went quiet")
}

/// Send the request, but give up when no answer starts.
pub async fn send(req: reqwest::RequestBuilder, patience: Patience, signal: Option<AbortSignal>) -> Result<reqwest::Response, ProviderError> {
    let send = tokio::time::timeout(patience.first, req.send());
    let sent = match signal {
        Some(sig) => tokio::select! {
            r = send => r,
            _ = sig.cancelled() => return Err(ProviderError::new(None, "Request aborted")),
        },
        None => send.await,
    };
    sent.map_err(|_| went_quiet())?.map_err(|e| ProviderError::new(None, format!("request failed: {e}")))
}

/// The text of a response as it arrives. Fails when the service goes quiet, and
/// keeps a letter whole when it is split over two pieces.
pub struct TextStream {
    bytes: ByteStream,
    signal: Option<AbortSignal>,
    patience: Patience,
    started: bool,
    last_progress: Instant,
    split: Vec<u8>,
}

impl TextStream {
    pub fn new(response: reqwest::Response, patience: Patience, signal: Option<AbortSignal>) -> Self {
        Self { bytes: Box::pin(response.bytes_stream()), signal, patience, started: false, last_progress: Instant::now(), split: Vec::new() }
    }

    /// A real piece of the answer arrived, not a ping.
    pub fn progress(&mut self) {
        self.started = true;
        self.last_progress = Instant::now();
    }

    /// `Ok(None)` at the end of the stream.
    pub async fn next(&mut self) -> Result<Option<String>, ProviderError> {
        let left = self.patience.only_pings.saturating_sub(self.last_progress.elapsed());
        let wait = left.min(if self.started { self.patience.quiet } else { self.patience.first });
        let next = tokio::time::timeout(wait, self.bytes.next());
        let next = match &self.signal {
            Some(sig) => tokio::select! {
                n = next => n,
                _ = sig.cancelled() => return Err(ProviderError::new(None, "Request was aborted")),
            },
            None => next.await,
        };
        match next.map_err(|_| went_quiet())? {
            Some(Ok(chunk)) => {
                self.split.extend_from_slice(&chunk);
                Ok(Some(take_text(&mut self.split)))
            }
            Some(Err(e)) => Err(ProviderError::new(None, format!("stream read error: {e}"))),
            None if self.split.is_empty() => Ok(None),
            None => Ok(Some(String::from_utf8_lossy(&std::mem::take(&mut self.split)).into_owned())),
        }
    }
}

/// Takes the text out of `bytes`, but leaves a letter that isn't complete yet.
fn take_text(bytes: &mut Vec<u8>) -> String {
    let keep = match std::str::from_utf8(bytes) {
        Err(e) if e.error_len().is_none() => bytes.len() - e.valid_up_to(),
        // Damaged text earlier on: only the last letter can still be incomplete.
        Err(_) => (1..=3.min(bytes.len()))
            .find(|n| matches!(std::str::from_utf8(&bytes[bytes.len() - n..]), Err(e) if e.valid_up_to() == 0 && e.error_len().is_none()))
            .unwrap_or(0),
        Ok(_) => 0,
    };
    let rest = bytes.split_off(bytes.len() - keep);
    String::from_utf8_lossy(&std::mem::replace(bytes, rest)).into_owned()
}

type ByteStream = Pin<Box<dyn Stream<Item = reqwest::Result<bytes::Bytes>> + Send>>;

/// A live SSE response: yields complete `data:` payloads in order.
pub struct SseStream {
    decoder: SseDecoder,
    text: TextStream,
    ready: VecDeque<String>,
    eof: bool,
}

impl SseStream {
    /// Next complete payload, `Ok(None)` at end of stream.
    pub async fn next(&mut self) -> Result<Option<String>, ProviderError> {
        loop {
            if let Some(frame) = self.ready.pop_front() {
                return Ok(Some(frame));
            }
            if self.eof {
                return Ok(None);
            }
            match self.text.next().await? {
                Some(text) => {
                    self.ready.extend(self.decoder.push(&text));
                    if !self.ready.is_empty() {
                        self.text.progress();
                    }
                }
                None => {
                    self.eof = true;
                    self.ready.extend(self.decoder.finish());
                }
            }
        }
    }

    /// Next payload that parses as JSON; `[DONE]` sentinels are skipped.
    pub async fn next_json(&mut self) -> Result<Option<Value>, ProviderError> {
        while let Some(frame) = self.next().await? {
            if frame.trim() == "[DONE]" {
                continue;
            }
            return serde_json::from_str::<Value>(&frame).map(Some).map_err(|e| {
                ProviderError::new(None, format!("malformed SSE frame: {e}: {}", truncate(&frame, 300)))
            });
        }
        Ok(None)
    }
}

/// POST `body` to `endpoint` with pi's retry policy and open it as SSE.
pub async fn open_sse(
    endpoint: &str,
    headers: &BTreeMap<String, String>,
    body: &Value,
    options: &StreamOptions,
) -> Result<SseStream, ProviderError> {
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| ProviderError::new(None, format!("http client: {e}")))?;
    let signal = options.signal.clone();
    let patience = Patience::for_endpoint(endpoint);
    let response = retry_provider_request(
        || {
            let client = client.clone();
            let signal = signal.clone();
            async move {
                let mut req = client.post(endpoint);
                for (k, v) in headers {
                    req = req.header(k.as_str(), v.as_str());
                }
                let resp = send(req.json(body), patience, signal).await?;
                let status = resp.status();
                if !status.is_success() {
                    let hdrs = resp
                        .headers()
                        .iter()
                        .map(|(k, v)| (k.to_string(), v.to_str().unwrap_or("").to_string()))
                        .collect();
                    let body_txt = resp.error_text().await;
                    return Err(ProviderError {
                        status: Some(status.as_u16()),
                        message: status.canonical_reason().unwrap_or("HTTP error").to_string(),
                        headers: hdrs,
                        body: Some(body_txt),
                    });
                }
                Ok(resp)
            }
        },
        options.max_retries,
        options.max_retry_delay_ms,
        options.signal.as_ref(),
    )
    .await?;
    Ok(SseStream {
        decoder: SseDecoder::new(),
        text: TextStream::new(response, patience, options.signal.clone()),
        ready: VecDeque::new(),
        eof: false,
    })
}

/// Emit the terminal event for a finished stream. Every adapter ends here, so
/// a stream never fails out-of-band: errors become an `Error` event carrying
/// the partial message with `stopReason` `error` or `aborted`.
pub async fn finish(tx: &Tx, output: &mut AssistantMessage, result: Result<(), ProviderError>, options: &StreamOptions) {
    let aborted = options.signal.as_ref().map_or(false, |s| s.is_aborted());
    let result = match result {
        Ok(()) if aborted => Err(ProviderError::new(None, "Request was aborted")),
        Ok(()) if output.stop_reason == StopReason::Pending => {
            Err(ProviderError::new(None, "Stream ended without a stop reason"))
        }
        Ok(()) if matches!(output.stop_reason, StopReason::Error | StopReason::Aborted) => Err(ProviderError::new(
            None,
            output.error_message.clone().unwrap_or_else(|| "An unknown error occurred".into()),
        )),
        other => other,
    };
    match result {
        Ok(()) => {
            push(tx, AssistantMessageEvent::Done { reason: output.stop_reason, message: output.clone() }).await;
        }
        Err(err) => {
            output.stop_reason = if aborted { StopReason::Aborted } else { StopReason::Error };
            output.error_message = Some(err.format());
            push(tx, AssistantMessageEvent::Error { reason: output.stop_reason, error: output.clone() }).await;
        }
    }
}

pub fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        s.chars().take(max).collect::<String>() + "…"
    }
}

/// FNV-1a 64-bit hex. Stable across runs; only needs to be unique-ish.
pub fn short_hash(s: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

pub fn sanitize_surrogates(s: &str) -> String {
    // Rust strings cannot hold lone surrogates; kept for parity with pi's call sites.
    s.to_string()
}

#[cfg(test)]
mod quiet_tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    const SHORT: Patience = Patience { first: Duration::from_millis(300), quiet: Duration::from_millis(300), only_pings: Duration::from_millis(700) };

    /// A service that sends `pieces`, then stays connected; `ping` repeats every 50 ms.
    async fn service(headers: bool, pieces: Vec<&'static [u8]>, ping: Option<&'static [u8]>) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let _ = sock.read(&mut [0u8; 4096]).await;
            if headers {
                sock.write_all(b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\n\r\n").await.unwrap();
            }
            for piece in pieces {
                sock.write_all(piece).await.unwrap();
                sock.flush().await.unwrap();
                tokio::time::sleep(Duration::from_millis(60)).await;
            }
            loop {
                tokio::time::sleep(Duration::from_millis(50)).await;
                if let Some(ping) = ping {
                    if sock.write_all(ping).await.is_err() { return; }
                }
            }
        });
        url
    }

    async fn read(url: &str) -> (Vec<String>, ProviderError) {
        let response = match send(reqwest::Client::new().post(url), SHORT, None).await {
            Ok(r) => r,
            Err(e) => return (Vec::new(), e),
        };
        let mut sse = SseStream { decoder: SseDecoder::new(), text: TextStream::new(response, SHORT, None), ready: VecDeque::new(), eof: false };
        let mut got = Vec::new();
        let end = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                match sse.next().await {
                    Ok(Some(frame)) => got.push(frame),
                    Ok(None) => panic!("the service never closes"),
                    Err(e) => return e,
                }
            }
        })
        .await
        .expect("a silent service must not keep the reply waiting");
        (got, end)
    }

    #[tokio::test]
    async fn a_service_that_goes_quiet_is_retried_not_waited_for() {
        for (headers, pieces, ping, want) in [
            (false, vec![], None, 0),
            (true, vec![], None, 0),
            (true, vec![&b"data: one\n\n"[..]], None, 1),
            (true, vec![&b"data: one\n\n"[..]], Some(&b": still here\n\n"[..]), 1),
        ] {
            let (got, end) = read(&service(headers, pieces, ping).await).await;
            assert_eq!(got.len(), want);
            assert!(crate::harness::retry::is_transient_provider_text(&end.format()), "{}", end.format());
        }
    }

    #[tokio::test]
    async fn a_letter_split_over_two_pieces_stays_whole() {
        let (got, _) = read(&service(true, vec![b"data: caf\xc3", b"\xa9 \xe6\x97", b"\xa5\n\n"], None).await).await;
        assert_eq!(got, ["caf\u{e9} \u{65e5}"]);
    }

    #[test]
    fn models_on_this_computer_get_more_time() {
        let local = Patience::for_endpoint("http://localhost:11434/v1/chat/completions");
        assert!(local.first > Patience::for_endpoint("https://api.example.com/v1").first);
    }
}
