//! Reading replies from other hosts with a size limit that holds while the
//! body streams in, so a reply without a Content-Length (chunked) can't fill
//! memory before anything checks its size.
//!
//! `resp.json_capped::<Value>(API)` in place of `resp.json::<Value>()`, and
//! `resp.error_text()` in place of `resp.text().await.unwrap_or_default()`
//! for the body of a failed request.

use serde::de::DeserializeOwned;

/// The start of an error reply, kept for a message or a log line.
pub const ERROR_BODY: usize = 64 * 1024;
/// Sign-in, status and other short replies.
pub const SMALL: usize = 1024 * 1024;
/// Ordinary API replies: lists, search results, market data.
pub const API: usize = 8 * 1024 * 1024;
/// Replies that carry content: tool results, mail, pictures, the model catalog.
pub const LARGE: usize = 32 * 1024 * 1024;

#[derive(Debug)]
pub enum BodyError {
    TooLarge(usize),
    Read(reqwest::Error),
    Json(serde_json::Error),
}

impl std::fmt::Display for BodyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BodyError::TooLarge(max) => write!(f, "the reply was too large (over {} MB), so zWork stopped reading it", max.div_ceil(1024 * 1024)),
            BodyError::Read(e) => write!(f, "{e}"),
            BodyError::Json(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for BodyError {}

pub(crate) trait CappedBody {
    /// The whole body, or `TooLarge` as soon as it passes `max` bytes.
    async fn bytes_capped(self, max: usize) -> Result<Vec<u8>, BodyError>;
    /// The body as text, at most `max` bytes. Decoded the way reqwest's
    /// `text()` does, so callers keep the behaviour they had: the charset in
    /// Content-Type (UTF-8 if none or unknown), a BOM wins, and malformed
    /// bytes become U+FFFD rather than an error. Chosen on purpose: these are
    /// pages, feeds and API replies shown to the model or the user, where a
    /// stray bad byte shouldn't cost the whole answer. Callers that need
    /// exact bytes use `bytes_capped`.
    async fn text_capped(self, max: usize) -> Result<String, BodyError>;
    /// The body parsed as JSON, at most `max` bytes.
    async fn json_capped<T: DeserializeOwned>(self, max: usize) -> Result<T, BodyError>;
    /// The first `ERROR_BODY` bytes as text; never fails (empty if unreadable).
    async fn error_text(self) -> String;
}

impl CappedBody for reqwest::Response {
    async fn bytes_capped(mut self, max: usize) -> Result<Vec<u8>, BodyError> {
        if self.content_length().is_some_and(|n| n > max as u64) {
            return Err(BodyError::TooLarge(max));
        }
        let mut body = Vec::new();
        while let Some(chunk) = self.chunk().await.map_err(BodyError::Read)? {
            if body.len() + chunk.len() > max {
                return Err(BodyError::TooLarge(max));
            }
            body.extend_from_slice(&chunk);
        }
        Ok(body)
    }

    async fn text_capped(self, max: usize) -> Result<String, BodyError> {
        let encoding = self
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .and_then(|ct| {
                ct.split(';').skip(1).find_map(|p| {
                    let (key, value) = p.split_once('=')?;
                    key.trim().eq_ignore_ascii_case("charset").then_some(value.trim())
                })
            })
            .and_then(|label| encoding_rs::Encoding::for_label(label.trim_matches('"').as_bytes()))
            .unwrap_or(encoding_rs::UTF_8);
        let body = self.bytes_capped(max).await?;
        Ok(encoding.decode(&body).0.into_owned())
    }

    async fn json_capped<T: DeserializeOwned>(self, max: usize) -> Result<T, BodyError> {
        serde_json::from_slice(&self.bytes_capped(max).await?).map_err(BodyError::Json)
    }

    async fn error_text(mut self) -> String {
        let mut body = Vec::new();
        while let Ok(Some(chunk)) = self.chunk().await {
            body.extend_from_slice(&chunk);
            if body.len() >= ERROR_BODY {
                body.truncate(ERROR_BODY);
                break;
            }
        }
        String::from_utf8_lossy(&body).into_owned()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::task::JoinHandle;

    /// A server that answers once with `chunks` pieces of 64 KB of `fill`,
    /// chunked (no Content-Length). The handle resolves to how many pieces
    /// it got out before the client hung up.
    pub(crate) async fn chunked_server(chunks: usize, fill: u8) -> (String, JoinHandle<usize>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let task = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut req = [0u8; 4096];
            let _ = sock.read(&mut req).await;
            let head = "HTTP/1.1 200 OK\r\ncontent-type: text/plain\r\ntransfer-encoding: chunked\r\n\r\n";
            if sock.write_all(head.as_bytes()).await.is_err() {
                return 0;
            }
            let piece = vec![fill; 64 * 1024];
            for sent in 0..chunks {
                let mut frame = format!("{:x}\r\n", piece.len()).into_bytes();
                frame.extend_from_slice(&piece);
                frame.extend_from_slice(b"\r\n");
                if sock.write_all(&frame).await.is_err() {
                    return sent;
                }
            }
            let _ = sock.write_all(b"0\r\n\r\n").await;
            chunks
        });
        (url, task)
    }

    /// Pieces the server got out, once the client has hung up. Socket buffers
    /// on both ends hold a few MB, so the server keeps writing until they
    /// fill; offering 256 pieces (16 MB) keeps that well under half.
    pub(crate) async fn pieces_sent(server: JoinHandle<usize>) -> usize {
        tokio::time::timeout(std::time::Duration::from_secs(10), server)
            .await
            .expect("the client never hung up")
            .unwrap()
    }

    /// A server that answers once with `body` and the given Content-Type.
    async fn fixed_server(content_type: &'static str, body: &'static [u8]) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut req = [0u8; 4096];
            let _ = sock.read(&mut req).await;
            let head = format!("HTTP/1.1 200 OK\r\ncontent-type: {content_type}\r\ncontent-length: {}\r\n\r\n", body.len());
            let _ = sock.write_all(head.as_bytes()).await;
            let _ = sock.write_all(body).await;
        });
        url
    }

    #[tokio::test]
    async fn chunked_replies_stop_at_the_cap_while_streaming() {
        // 256 x 64 KB = 16 MB offered against a 1 MB cap.
        let (url, server) = chunked_server(256, b'a').await;
        let err = reqwest::get(&url).await.unwrap().text_capped(SMALL).await.unwrap_err();
        assert!(matches!(err, BodyError::TooLarge(_)), "{err}");
        assert_eq!(err.to_string(), "the reply was too large (over 1 MB), so zWork stopped reading it");
        let sent = pieces_sent(server).await;
        assert!(sent < 128, "read most of the body ({sent} of 256 pieces) before refusing it");

        // Under the cap, the reply arrives whole.
        let (url, server) = chunked_server(2, b'a').await;
        assert_eq!(reqwest::get(&url).await.unwrap().bytes_capped(SMALL).await.unwrap().len(), 128 * 1024);
        assert_eq!(pieces_sent(server).await, 2);
    }

    #[tokio::test]
    async fn a_content_length_over_the_cap_is_refused_before_reading() {
        let url = fixed_server("application/json", b"[1,2,3]").await;
        let err = reqwest::get(&url).await.unwrap().json_capped::<serde_json::Value>(4).await.unwrap_err();
        assert!(matches!(err, BodyError::TooLarge(4)), "{err}");
    }

    #[tokio::test]
    async fn text_follows_the_charset_and_replaces_bad_bytes() {
        // Latin-1 declared: decoded, not mangled.
        let url = fixed_server("text/html; Charset=ISO-8859-1", b"caf\xe9").await;
        assert_eq!(reqwest::get(&url).await.unwrap().text_capped(SMALL).await.unwrap(), "caf\u{e9}");
        // No charset, invalid UTF-8: kept, with the bad byte replaced.
        let url = fixed_server("text/plain", b"ok \xff end").await;
        assert_eq!(reqwest::get(&url).await.unwrap().text_capped(SMALL).await.unwrap(), "ok \u{fffd} end");
    }

    #[tokio::test]
    async fn error_text_keeps_only_the_start() {
        let (url, server) = chunked_server(256, b'e').await;
        let text = reqwest::get(&url).await.unwrap().error_text().await;
        assert_eq!(text.len(), ERROR_BODY);
        assert!(pieces_sent(server).await < 128);
    }
}
