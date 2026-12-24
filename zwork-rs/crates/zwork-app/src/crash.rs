//! A crash of the window goes to the error reports like a React screen crash
//! (`POST /api/errors/render`). The backend sends it only when error reports
//! are on in Settings, with secrets and home paths scrubbed, and throttled.

use std::io::Write;
use std::net::TcpStream;
use std::sync::OnceLock;
use std::time::Duration;

static TARGET: OnceLock<(String, String)> = OnceLock::new();
static LAST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The local backend to report to: its base URL and this run's token.
pub fn set_target(base: &str, token: &str) {
    let _ = TARGET.set((base.to_string(), token.to_string()));
}

/// Reports every panic, then lets the usual hook print it.
pub fn install() {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        // One report a second at most: each waits up to a second on a stuck backend.
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
        let quiet = now.saturating_sub(LAST.swap(now, std::sync::atomic::Ordering::Relaxed)) < 1000;
        if let (Some((base, token)), false) = (TARGET.get(), quiet) {
            let msg = info
                .payload()
                .downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| info.payload().downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "The window stopped".into());
            let (file, line) = info.location().map(|l| (l.file(), l.line())).unwrap_or(("", 0));
            let _ = post(base, token, &report_body(&msg, file, line));
        }
        prev(info);
    }));
}

/// `{message, component}` as `RenderCrash` reads it: the file name only, never a full path.
fn report_body(msg: &str, file: &str, line: u32) -> String {
    let name = std::path::Path::new(file).file_stem().and_then(|s| s.to_str()).unwrap_or("app");
    // The backend cuts a message at its first quote or backtick (as in "called `Option::unwrap()`"),
    // so the place goes first and in the component too.
    let component: String = format!("native_{name}_{line}").chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').take(60).collect();
    serde_json::json!({ "message": format!("{name}:{line}: {msg}"), "component": component }).to_string()
}

/// A blocking request with short timeouts: the process may be about to end.
fn post(base: &str, token: &str, body: &str) -> std::io::Result<()> {
    let host = base.trim_start_matches("http://").trim_end_matches('/');
    let addr = host.parse().map_err(|_| std::io::Error::other("not a local address"))?;
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_millis(500))?;
    s.set_write_timeout(Some(Duration::from_millis(500)))?;
    write!(
        s,
        "POST /api/errors/render HTTP/1.1\r\nHost: {host}\r\nx-zwork-token: {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn a_crash_is_posted_with_the_file_name_only() {
        let body = report_body("index out of bounds", "/home/someone/zwork/src/ui/views/genui_view.rs", 52);
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v["component"], "native_genui_view_52");
        assert_eq!(v["message"], "genui_view:52: index out of bounds");
        assert!(!body.contains("/home/"));

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        post(&base, "tok", &body).unwrap();
        let mut got = String::new();
        listener.accept().unwrap().0.read_to_string(&mut got).unwrap();
        assert!(got.starts_with("POST /api/errors/render HTTP/1.1\r\n"));
        assert!(got.contains("x-zwork-token: tok\r\n") && got.ends_with(&body));
        assert!(post("http://not-an-address", "t", "{}").is_err());
    }
}
