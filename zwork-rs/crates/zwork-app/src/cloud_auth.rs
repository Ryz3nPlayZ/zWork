//! Desktop Google sign-in: opens the system browser to the cloud OAuth start
//! page and captures the one-time code on a loopback listener (same flow the
//! Tauri host implemented in `begin_desktop_auth`).

use std::process::Command;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use crate::api::{ApiError, CloudApi};

pub fn open_url(url: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        // Pass the URL quoted through raw_arg: `&` in the query string would
        // otherwise split the command inside `cmd /C start`.
        Command::new("cmd")
            .arg("/C")
            .raw_arg(format!("start \"\" \"{url}\""))
            .creation_flags(0x0800_0000)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("couldn't open the browser: {e}"))
    }
    #[cfg(target_os = "macos")]
    {
        Command::new("open").arg(url).spawn().map(|_| ()).map_err(|e| e.to_string())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        Command::new("xdg-open").arg(url).spawn().map(|_| ()).map_err(|e| e.to_string())
    }
}

pub async fn google_desktop_auth(cloud: &CloudApi) -> Result<serde_json::Value, String> {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.map_err(|e| format!("couldn't start the sign-in listener: {e}"))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let nonce = uuid::Uuid::new_v4().to_string();
    let start = format!("https://api.tryzwork.app/api/desktop/auth/start?port={port}&nonce={nonce}");
    open_url(&start)?;

    let deadline = tokio::time::Instant::now() + Duration::from_secs(240);
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err("Sign-in timed out. Try again.".into());
        }
        let (mut sock, _) = match tokio::time::timeout(remaining, listener.accept()).await {
            Ok(Ok(s)) => s,
            Ok(Err(e)) => return Err(format!("sign-in listener failed: {e}")),
            Err(_) => return Err("Sign-in timed out. Try again.".into()),
        };
        let mut buf = vec![0u8; 8192];
        let n = match tokio::time::timeout(Duration::from_secs(5), sock.read(&mut buf)).await {
            Ok(Ok(n)) => n,
            _ => continue,
        };
        let req = String::from_utf8_lossy(&buf[..n]);
        let Some(first) = req.lines().next() else { continue };
        let path = first.split_whitespace().nth(1).unwrap_or("/");
        let Some(query) = path.split_once('?').map(|(_, q)| q) else {
            let _ = respond(&mut sock, "Waiting for sign-in...", 200).await;
            continue;
        };
        let params = parse_query(query);
        let code = params.get("code").cloned().unwrap_or_default();
        let got_nonce = params.get("nonce").cloned().unwrap_or_default();
        if code.is_empty() {
            let err = params.get("error").cloned().unwrap_or_else(|| "Sign-in was cancelled.".into());
            let _ = respond(&mut sock, &format!("zWork sign-in failed: {err}"), 400).await;
            return Err(err);
        }
        if got_nonce != nonce {
            let _ = respond(&mut sock, "Invalid sign-in state. Please try again.", 400).await;
            return Err("Sign-in state did not match. Try again.".into());
        }
        let _ = respond(&mut sock, "You're signed in to zWork. You can close this tab and return to the app.", 200).await;
        break match cloud.exchange_code(&code).await {
            Ok(v) => Ok(v),
            Err(e) => Err(cloud_error_text(&e)),
        };
    }
}

async fn respond(sock: &mut tokio::net::TcpStream, message: &str, status: u16) -> std::io::Result<()> {
    let body = format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>zWork</title><style>body{{font-family:system-ui,Segoe UI,sans-serif;background:#f2f0e8;color:#302e28;display:flex;align-items:center;justify-content:center;height:100vh;margin:0}}main{{max-width:420px;text-align:center;padding:32px}}h1{{font-weight:600;font-size:22px}}</style></head><body><main><h1>zWork</h1><p>{}</p></main></body></html>",
        escape_html(message)
    );
    let reason = if status == 200 { "OK" } else { "Bad Request" };
    let resp = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    sock.write_all(resp.as_bytes()).await?;
    sock.shutdown().await.ok();
    Ok(())
}

fn parse_query(q: &str) -> std::collections::HashMap<String, String> {
    q.split('&')
        .filter_map(|kv| {
            let (k, v) = kv.split_once('=')?;
            Some((percent_decode(k), percent_decode(v)))
        })
        .collect()
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => {
                if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                    out.push(v);
                    i += 3;
                    continue;
                }
                out.push(b'%');
                i += 1;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).to_string()
}

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Human-friendly text for a failed cloud request.
pub fn cloud_error_text(e: &ApiError) -> String {
    match e {
        ApiError::Status { status, body } => {
            let msg = serde_json::from_str::<serde_json::Value>(body)
                .ok()
                .and_then(|v| {
                    v.get("message")
                        .or_else(|| v.get("error"))
                        .or_else(|| v.get("detail"))
                        .and_then(|m| m.as_str().map(str::to_string))
                })
                .filter(|m| !m.trim().is_empty());
            match msg {
                Some(m) => m,
                None if *status == 401 => "Email or password is incorrect.".into(),
                None if *status == 403 => "This account can't sign in right now.".into(),
                None if *status >= 500 => "The zWork service is having trouble. Try again in a moment.".into(),
                None => format!("Sign-in failed (HTTP {status})."),
            }
        }
        ApiError::Network(_) => "Can't reach the zWork service. Check your internet connection.".into(),
        other => other.to_string(),
    }
}
