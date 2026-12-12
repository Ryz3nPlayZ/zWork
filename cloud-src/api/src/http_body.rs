//! Reading replies from other hosts (model providers, Stripe, Composio,
//! Google, GitHub, Linear, the auth service) with a size limit that holds
//! while the body streams in, so a reply without a Content-Length (chunked)
//! can't fill memory before anything checks its size.
//!
//! The same helper as the desktop backend's `sidecar-rust/src/http_body.rs`;
//! the two crates don't share code.

use serde::de::DeserializeOwned;

/// The start of an error reply, kept for a message or a log line.
pub const ERROR_BODY: usize = 64 * 1024;
/// Sign-in, session and other short replies.
pub const SMALL: usize = 1024 * 1024;
/// Ordinary API replies: lists, catalogs, billing data.
pub const API: usize = 8 * 1024 * 1024;
/// Replies that carry content: model answers and tool results.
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
            BodyError::TooLarge(max) => write!(f, "reply over {} MB, stopped reading", max.div_ceil(1024 * 1024)),
            BodyError::Read(e) => write!(f, "{e}"),
            BodyError::Json(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for BodyError {}

pub(crate) trait CappedBody {
    /// The whole body, or `TooLarge` as soon as it passes `max` bytes.
    async fn bytes_capped(self, max: usize) -> Result<Vec<u8>, BodyError>;
    /// The body as UTF-8 text, at most `max` bytes. Every text reply here is
    /// a JSON API's, so bad bytes are replaced rather than refused, as
    /// reqwest's `text()` did for a UTF-8 reply.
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
        let body = self.bytes_capped(max).await?;
        Ok(String::from_utf8(body).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned()))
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
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::task::JoinHandle;

    /// Answers once with `chunks` chunked pieces of 64 KB; resolves to how
    /// many it got out before the client hung up.
    async fn chunked_server(chunks: usize) -> (String, JoinHandle<usize>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let task = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut req = [0u8; 4096];
            let _ = sock.read(&mut req).await;
            let head = "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ntransfer-encoding: chunked\r\n\r\n";
            if sock.write_all(head.as_bytes()).await.is_err() {
                return 0;
            }
            let piece = vec![b' '; 64 * 1024];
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

    #[tokio::test]
    async fn chunked_replies_stop_at_the_cap_while_streaming() {
        // 256 x 64 KB = 16 MB offered against a 1 MB cap. Socket buffers let
        // a few MB out before the server notices the hang-up.
        let (url, server) = chunked_server(256).await;
        let err = reqwest::get(&url).await.unwrap().json_capped::<serde_json::Value>(SMALL).await.unwrap_err();
        assert!(matches!(err, BodyError::TooLarge(_)), "{err}");
        let sent = tokio::time::timeout(std::time::Duration::from_secs(10), server).await.unwrap().unwrap();
        assert!(sent < 128, "read most of the body ({sent} of 256 pieces) before refusing it");
    }

    #[tokio::test]
    async fn error_text_keeps_only_the_start() {
        let (url, server) = chunked_server(256).await;
        assert_eq!(reqwest::get(&url).await.unwrap().error_text().await.len(), ERROR_BODY);
        let sent = tokio::time::timeout(std::time::Duration::from_secs(10), server).await.unwrap().unwrap();
        assert!(sent < 128);
    }
}
