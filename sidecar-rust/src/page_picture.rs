//! Pictures for the cards in a reply: a hotel, a product, a person. A card
//! names a page; its picture is the one that page offers for sharing
//! (og:image). Only pages a search found or the assistant read count, so a
//! made-up or loaded link never sets off a request, and the chat window itself
//! never loads anything from the web.

use std::collections::HashMap;
use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use axum::extract::Query;
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use sha2::{Digest, Sha256};

use crate::harness::tools::{image::detect_supported_image_mime_type, web_fetch::BROWSER_UA};
use crate::sync_util::Unpoison;

const TIMEOUT: Duration = Duration::from_secs(10);
const MAX_BYTES: usize = 5 * 1024 * 1024;
/// Pictures kept on disk, so an old chat still shows them.
const KEPT: usize = 300;

/// What is known of a page's picture.
#[derive(Clone)]
enum Page {
    /// A search found the page; nobody has read it yet.
    Found(String),
    /// Read. Where its picture is, if it has one.
    Read(Option<Picture>),
}

#[derive(Clone)]
struct Picture {
    url: String,
    /// The site the page itself came from.
    home: String,
}

fn pages() -> &'static Mutex<HashMap<String, Page>> {
    static PAGES: OnceLock<Mutex<HashMap<String, Page>>> = OnceLock::new();
    PAGES.get_or_init(Default::default)
}

/// The same page however it was written: no www, trailing slash, #part or tracking.
fn key(url: &str) -> Option<String> {
    let u = reqwest::Url::parse(url.trim()).ok().filter(|u| matches!(u.scheme(), "http" | "https"))?;
    let host = u.host_str()?.trim_start_matches("www.").to_string();
    let port = u.port().map(|p| format!(":{p}")).unwrap_or_default();
    let query: Vec<String> = u.query_pairs().filter(|(k, _)| !k.starts_with("utm_")).map(|(k, v)| format!("{k}={v}")).collect();
    Some(format!("{host}{port}{}?{}", u.path().trim_end_matches('/'), query.join("&")))
}

fn note(url: &str, page: Page) {
    let Some(key) = key(url) else { return };
    let mut known = pages().lock_unpoisoned();
    // shortcut: starts over when full; a long-running engine then only misses pictures of older, never opened cards.
    if known.len() >= 5_000 {
        known.clear();
    }
    if matches!(page, Page::Found(_)) && known.contains_key(&key) {
        return;
    }
    known.insert(key, page);
}

/// The pages a search came back with ("URL: ..." lines).
pub fn found(results: &str) {
    for url in results.lines().filter_map(|l| l.strip_prefix("URL: ")) {
        note(url, Page::Found(url.trim().to_string()));
    }
}

/// A page that was read, under the address asked for and the one it ended up at.
pub fn read(url: &str, final_url: &str, html: &str) {
    let picture = shared_image(html, final_url).zip(site(final_url)).map(|(url, home)| Picture { url, home });
    note(url, Page::Read(picture.clone()));
    note(final_url, Page::Read(picture));
}

/// The picture a page offers when someone shares it.
fn shared_image(html: &str, base: &str) -> Option<String> {
    static META: OnceLock<regex::Regex> = OnceLock::new();
    static ATTR: OnceLock<regex::Regex> = OnceLock::new();
    let meta = META.get_or_init(|| regex::Regex::new(r"(?is)<meta\s[^>]*>").unwrap());
    let attr = ATTR.get_or_init(|| regex::Regex::new(r#"(?is)\b(property|name|content)\s*=\s*(?:"([^"]*)"|'([^']*)')"#).unwrap());
    let base = reqwest::Url::parse(base).ok()?;
    let mut spare = None;
    for tag in meta.find_iter(html) {
        let (mut what, mut content) = (String::new(), String::new());
        for a in attr.captures_iter(tag.as_str()) {
            let value = a.get(2).or(a.get(3)).map_or("", |m| m.as_str()).trim().to_string();
            if a[1].eq_ignore_ascii_case("content") { content = value } else { what = value.to_ascii_lowercase() }
        }
        if content.is_empty() {
            continue;
        }
        let url = || base.join(&content.replace("&amp;", "&")).ok().filter(|u| matches!(u.scheme(), "http" | "https")).map(String::from);
        match what.as_str() {
            "og:image" | "og:image:url" | "og:image:secure_url" => return url(),
            "twitter:image" | "twitter:image:src" if spare.is_none() => spare = url(),
            _ => {}
        }
    }
    spare
}

fn dir() -> PathBuf {
    crate::paths::home_dir().join("page-pictures")
}

#[derive(serde::Deserialize)]
pub struct Ask {
    url: String,
}

/// `GET /api/page-picture?url=`: the picture, or 404 when the page has none we may show.
pub async fn get(Query(ask): Query<Ask>) -> Response {
    let none = || StatusCode::NOT_FOUND.into_response();
    let Some(key) = key(&ask.url) else { return none() };
    let file = dir().join(Sha256::digest(key.as_bytes()).iter().map(|b| format!("{b:02x}")).collect::<String>());
    let bytes = match tokio::fs::read(&file).await {
        Ok(bytes) => bytes,
        Err(_) => {
            let Some(bytes) = tokio::time::timeout(2 * TIMEOUT, load(&key)).await.ok().flatten() else { return none() };
            keep(&file, &bytes).await;
            bytes
        }
    };
    match detect_supported_image_mime_type(&bytes) {
        Some(mime) => ([(header::CONTENT_TYPE, mime), (header::X_CONTENT_TYPE_OPTIONS, "nosniff")], bytes).into_response(),
        None => none(),
    }
}

async fn load(key: &str) -> Option<Vec<u8>> {
    let page = pages().lock_unpoisoned().get(key).cloned()?;
    let picture = match page {
        Page::Read(picture) => picture,
        Page::Found(url) => {
            match fetch(&url, "").await {
                Some((final_url, bytes)) => read(&url, &final_url, &String::from_utf8_lossy(&bytes)),
                // A page that refuses now is not asked again for every card.
                None => note(&url, Page::Read(None)),
            }
            match pages().lock_unpoisoned().get(key).cloned() {
                Some(Page::Read(picture)) => picture,
                _ => None,
            }
        }
    }?;
    let (_, bytes) = fetch(&picture.url, &picture.home).await?;
    detect_supported_image_mime_type(&bytes).map(|_| bytes)
}

/// "host:port" of a web address.
fn site(url: &str) -> Option<String> {
    let u = reqwest::Url::parse(url).ok().filter(|u| matches!(u.scheme(), "http" | "https"))?;
    Some(format!("{}:{}", u.host_str()?, u.port_or_known_default()?))
}

/// What is at `url`, and where it ended up. Only from the open web or from
/// `home`: a page says where its picture is, and must not be able to point
/// zWork at the router or another machine on the user's own network.
async fn fetch(url: &str, home: &str) -> Option<(String, Vec<u8>)> {
    let mut url = reqwest::Url::parse(url).ok()?;
    for _ in 0..6 {
        let at = site(url.as_str())?;
        let addr = tokio::net::lookup_host(at.as_str()).await.ok()?.next()?;
        if at != home && !on_the_open_web(addr.ip()) {
            return None;
        }
        let client = reqwest::Client::builder()
            .user_agent(BROWSER_UA)
            .timeout(TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .resolve(url.host_str()?, addr) // the address just checked, not a second answer
            .build()
            .ok()?;
        let mut resp = client.get(url.clone()).header("Accept-Language", "en-US,en;q=0.9").send().await.ok()?;
        if resp.status().is_redirection() {
            url = url.join(resp.headers().get(header::LOCATION)?.to_str().ok()?).ok()?;
            continue;
        }
        if !resp.status().is_success() {
            return None;
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = resp.chunk().await.ok()? {
            bytes.extend_from_slice(&chunk);
            if bytes.len() > MAX_BYTES {
                return None;
            }
        }
        return Some((url.to_string(), bytes));
    }
    None
}

fn on_the_open_web(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(ip) => {
            let [a, b, ..] = ip.octets();
            !(ip.is_private() || ip.is_loopback() || ip.is_link_local() || ip.is_multicast() || ip.is_broadcast() || a == 0 || (a == 100 && (64..128).contains(&b)))
        }
        IpAddr::V6(ip) => {
            let first = ip.segments()[0];
            !(ip.is_loopback() || ip.is_unspecified() || ip.is_multicast() || first & 0xfe00 == 0xfc00 || first & 0xffc0 == 0xfe80)
        }
    }
}

async fn keep(file: &std::path::Path, bytes: &[u8]) {
    let dir = dir();
    if tokio::fs::create_dir_all(&dir).await.is_err() || tokio::fs::write(file, bytes).await.is_err() {
        return;
    }
    let mut kept: Vec<_> = std::fs::read_dir(&dir).into_iter().flatten().flatten()
        .filter_map(|f| Some((f.metadata().ok()?.modified().ok()?, f.path())))
        .collect();
    kept.sort();
    for (_, old) in kept.iter().take(kept.len().saturating_sub(KEPT)) {
        let _ = std::fs::remove_file(old);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_the_picture_a_page_offers_for_sharing() {
        let page = "https://hotel.example/rooms/one";
        let at = |html: &str| shared_image(html, page);
        assert_eq!(at(r#"<meta property="og:image" content="https://cdn.example/a.jpg?w=1&amp;h=2">"#).as_deref(), Some("https://cdn.example/a.jpg?w=1&h=2"));
        assert_eq!(at("<META content='/b.png' name='twitter:image'/>").as_deref(), Some("https://hotel.example/b.png"));
        assert_eq!(at(r#"<meta name="twitter:image" content="/b.png"><meta property="og:image" content="c.png">"#).as_deref(), Some("https://hotel.example/rooms/c.png"), "og:image wins");
        assert_eq!(at(r#"<meta property="og:image" content="">"#), None);
        assert_eq!(at(r#"<meta property="og:image" content="data:image/png;base64,AAAA">"#), None);
        assert_eq!(at("<img src='/hero.jpg'><p>No sharing picture"), None);
    }

    #[test]
    fn the_same_page_written_differently_is_one_page() {
        assert_eq!(key("https://www.hotel.example/rooms/?utm_source=x#top"), key("http://hotel.example/rooms"));
        assert_ne!(key("https://hotel.example/rooms?id=1"), key("https://hotel.example/rooms?id=2"));
        assert_eq!(key("file:///etc/passwd"), None);
        assert_eq!(key("not a link"), None);
    }

    /// A small site on this machine: "/pic" is a picture, "/away" sends you to `away`.
    async fn small_site(away: String) -> String {
        use axum::{response::Redirect, routing::get, Router};
        let app = Router::new()
            .route("/pic", get(|| async { b"\x89PNG\r\n\x1a\n picture".to_vec() }))
            .route("/away", get(move || async move { Redirect::temporary(&away) }));
        let at = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let home = at.local_addr().unwrap().to_string();
        tokio::spawn(async move { axum::serve(at, app).await.unwrap() });
        home
    }

    #[tokio::test]
    async fn a_page_cannot_point_at_the_users_own_network() {
        let other = small_site(String::new()).await;
        let home = small_site(format!("http://{other}/pic")).await;
        assert!(fetch(&format!("http://{home}/pic"), &home).await.is_some(), "its own site is fine");
        assert!(fetch(&format!("http://{other}/pic"), &home).await.is_none(), "another machine here is not");
        assert!(fetch(&format!("http://{home}/away"), &home).await.is_none(), "nor by way of a redirect");
        for (ip, open) in [
            ("93.184.216.34", true), ("2606:2800:220:1::1", true),
            ("192.168.1.1", false), ("10.0.0.8", false), ("169.254.169.254", false), ("100.100.1.1", false), ("0.0.0.0", false),
            ("::1", false), ("fd00::1", false), ("fe80::1", false), ("::ffff:192.168.1.1", false),
        ] {
            assert_eq!(on_the_open_web(ip.parse().unwrap()), open, "{ip}");
        }
    }

    #[tokio::test]
    async fn only_pages_that_were_found_or_read_get_a_picture() {
        assert!(load(&key("https://never-seen.example/?secret=1").unwrap()).await.is_none());
        found("Title: A\nURL: https://seen.example/a\nnice\n\n---\n\nTitle: B\nURL: https://seen.example/b\n");
        assert!(matches!(pages().lock_unpoisoned().get("seen.example/b?"), Some(Page::Found(u)) if u == "https://seen.example/b"));
        read("https://seen.example/a", "https://seen.example/a", r#"<meta property="og:image" content="/a.jpg">"#);
        found("URL: https://seen.example/a");
        assert!(matches!(pages().lock_unpoisoned().get("seen.example/a?"), Some(Page::Read(Some(p))) if p.url.ends_with("/a.jpg")), "reading it says more than finding it again");
    }

    /// Real pages: cargo test live_page_picture -- --ignored --nocapture
    #[tokio::test]
    #[ignore = "goes to the web"]
    async fn live_page_picture() {
        for url in ["https://en.wikipedia.org/wiki/The_Peninsula_Shanghai", "https://www.apple.com/macbook-air/", "https://example.com/"] {
            found(&format!("URL: {url}"));
            let got = load(&key(url).unwrap()).await;
            println!("{url}: {:?}", got.map(|b| (b.len(), detect_supported_image_mime_type(&b))));
        }
    }
}
