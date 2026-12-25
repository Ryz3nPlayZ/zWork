//! `generate_image`: one image from a prompt, made by the zWork cloud
//! (`POST /api/images/generate`, billed to the user's plan) and saved to the
//! workspace outputs folder.

use crate::http_body::{self, CappedBody};
use base64::Engine;
use serde_json::{json, Value};
use std::time::Duration;

/// Same list the cloud accepts.
pub const ASPECTS: &[&str] = &["1:1", "2:3", "3:2", "3:4", "4:3", "4:5", "5:4", "9:16", "16:9", "21:9"];

pub async fn execute(params: &Value, chat_id: &str) -> Result<String, String> {
    let settings = crate::settings::load();
    let token = settings.api_keys.get("zwork_router").cloned().unwrap_or_default();
    let base = settings.provider_config.get("zwork_router").and_then(|m| m.get("base_url")).filter(|b| !b.is_empty()).cloned()
        .unwrap_or_else(|| "https://api.tryzwork.app/api".into());
    generate(&base, &token, params, chat_id, &crate::paths::workspace_outputs_dir()).await
}

/// The cloud picks the model (see `image_route` in the API): Seedream by
/// default, GPT Image when `exact` or `animate` is set on a paid plan.
async fn generate(base: &str, token: &str, params: &Value, chat_id: &str, out_dir: &std::path::Path) -> Result<String, String> {
    let prompt = params.get("prompt").and_then(|v| v.as_str()).unwrap_or("").trim();
    if prompt.is_empty() {
        return Err("Say what the image should show.".into());
    }
    let aspect = params.get("aspect").and_then(|v| v.as_str()).filter(|a| ASPECTS.contains(a)).unwrap_or("1:1");
    let exact = params.get("exact").and_then(|v| v.as_bool()).unwrap_or(false);
    let animate = params.get("animate").and_then(|v| v.as_bool()).unwrap_or(false);
    if token.trim().is_empty() {
        return Err("Making images needs a zWork account. Sign in from Settings, then try again.".into());
    }

    let resp = reqwest::Client::new()
        .post(format!("{}/images/generate", base.trim_end_matches('/')))
        .bearer_auth(token.trim())
        .header("x-zwork-chat-id", chat_id)
        .timeout(Duration::from_secs(if animate { 300 } else { 120 }))
        .json(&json!({ "prompt": prompt, "aspect": aspect, "exact": exact, "animate": animate }))
        .send()
        .await
        .map_err(|e| format!("Couldn't reach zWork to make the image: {e}"))?;
    let status = resp.status();
    let text = match resp.text_capped(http_body::LARGE).await {
        Err(e @ http_body::BodyError::TooLarge(_)) => return Err(format!("Couldn't read the image zWork made: {e}")),
        r => r.unwrap_or_default(),
    };
    let body: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    if !status.is_success() {
        let detail = error_detail(&body, &text, status.as_u16());
        let detail = detail.as_str();
        return Err(match status.as_u16() {
            401 => "Making images needs a zWork account. Sign in from Settings, then try again.".into(),
            403 if detail == "animated_images_need_a_paid_plan" => "Animated GIFs need a paid zWork plan. A still picture can be made instead if the user wants one.".into(),
            429 => "You've used this period's allowance. It refills soon; nothing was charged for this one.".into(),
            _ => format!("The image couldn't be made ({detail}). Nothing was charged."),
        });
    }

    let image = body.get("image").and_then(|v| v.as_str()).unwrap_or("");
    let bytes = decode(image).await?;
    let path = out_dir.join(format!("{}.{}", file_stem(prompt), sniff_ext(&bytes)));
    std::fs::write(&path, &bytes).map_err(|e| format!("The image was made but couldn't be saved: {e}"))?;

    let note = if animate && sniff_ext(&bytes) != "gif" {
        "This came back as a still picture, not an animation. Tell the user that plainly."
    } else {
        "The image is shown to the user in the chat. Don't repeat the path unless asked."
    };
    Ok(json!({
        "path": path.to_string_lossy(),
        "aspect": aspect,
        "note": note,
    })
    .to_string())
}

/// Why the cloud refused. Its errors come as plain text (`(StatusCode, String)`),
/// older ones as `{"error": ...}`; either way the user sees the real reason.
fn error_detail(body: &Value, text: &str, status: u16) -> String {
    if let Some(e) = body.get("error").and_then(|v| v.as_str()) {
        return e.to_string();
    }
    let t = text.trim();
    if t.is_empty() { format!("error {status}") } else { t.chars().take(200).collect() }
}

/// The cloud returns a data URL, or (some models) an https link.
async fn decode(image: &str) -> Result<Vec<u8>, String> {
    if let Some(rest) = image.strip_prefix("data:image/") {
        let (_, data) = rest.split_once(',').ok_or("The image came back damaged. Nothing was charged.")?;
        return base64::engine::general_purpose::STANDARD.decode(data.trim()).map_err(|_| "The image came back damaged.".to_string());
    }
    if image.starts_with("https://") {
        let bytes = reqwest::get(image).await.and_then(|r| r.error_for_status()).map_err(|e| format!("Couldn't download the image: {e}"))?
            
            .bytes_capped(http_body::LARGE).await.map_err(|e| format!("Couldn't download the image: {e}"))?;
        return Ok(bytes);
    }
    Err("No image came back. Nothing was charged.".into())
}

/// File extension from the bytes themselves: a link or a mislabelled data
/// URL can't make a GIF land as `.png` (and stop animating).
fn sniff_ext(bytes: &[u8]) -> &'static str {
    match bytes {
        [0xFF, 0xD8, 0xFF, ..] => "jpg",
        [b'G', b'I', b'F', b'8', ..] => "gif",
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => "webp",
        _ => "png",
    }
}

/// "A watercolour fox in snow" → "a-watercolour-fox-in-snow-3f9a1c"
fn file_stem(prompt: &str) -> String {
    let words: Vec<String> = prompt
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .take(6)
        .map(|w| w.to_lowercase())
        .collect();
    let id = uuid::Uuid::new_v4().simple().to_string();
    let lead = if words.is_empty() { "image".to_string() } else { words.join("-") };
    format!("{lead}-{}", &id[..6])
}

#[cfg(test)]
mod tests {
    #[test]
    fn error_detail_reads_plain_text_and_json() {
        use super::error_detail;
        assert_eq!(error_detail(&serde_json::Value::Null, "animated_images_need_a_paid_plan", 403), "animated_images_need_a_paid_plan");
        assert_eq!(error_detail(&serde_json::json!({"error": "bad_aspect"}), "", 400), "bad_aspect");
        assert_eq!(error_detail(&serde_json::Value::Null, "  ", 502), "error 502");
    }

    use super::*;

    #[tokio::test]
    async fn decodes_data_url_and_names_file() {
        let png = base64::engine::general_purpose::STANDARD.encode([0x89, b'P', b'N', b'G']);
        let bytes = decode(&format!("data:image/png;base64,{png}")).await.unwrap();
        assert_eq!((bytes.len(), sniff_ext(&bytes)), (4, "png"));
        assert_eq!(sniff_ext(b"GIF89a..."), "gif");
        assert_eq!(sniff_ext(&[0xFF, 0xD8, 0xFF, 0xE0]), "jpg");
        assert_eq!(sniff_ext(b"RIFF\0\0\0\0WEBPVP8 "), "webp");
        assert!(decode("javascript:alert(1)").await.is_err());
        assert!(file_stem("A watercolour fox, in snow!").starts_with("a-watercolour-fox-in-snow-"));
        assert!(file_stem("…").starts_with("image-"));
    }

    /// Stubbed cloud: the tool forwards `exact`, and a GIF reply (even one
    /// labelled as PNG) is saved as `.gif`.
    #[tokio::test]
    async fn saves_stubbed_gif_and_forwards_exact() {
        use axum::{routing::post, Json, Router};
        use std::sync::{Arc, Mutex};
        let seen: Arc<Mutex<Option<Value>>> = Arc::default();
        let seen2 = seen.clone();
        let gif = base64::engine::general_purpose::STANDARD.encode(b"GIF89a\x01\0\x01\0");
        let app = Router::new().route(
            "/api/images/generate",
            post(move |Json(body): Json<Value>| {
                *seen2.lock().unwrap() = Some(body);
                let gif = gif.clone();
                async move { Json(json!({ "image": format!("data:image/png;base64,{gif}"), "model": "stub" })) }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let dir = std::env::temp_dir().join(format!("zwork-img-test-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let out = generate(&format!("http://{addr}/api"), "tok", &json!({ "prompt": "Sign saying OPEN", "exact": true, "animate": true }), "c1", &dir)
            .await
            .unwrap();
        let path = serde_json::from_str::<Value>(&out).unwrap()["path"].as_str().unwrap().to_string();
        assert!(path.ends_with(".gif"), "{path}");
        assert!(std::fs::read(&path).unwrap().starts_with(b"GIF89a"));
        let sent = seen.lock().unwrap().clone().unwrap();
        assert_eq!((sent["exact"].as_bool(), sent["aspect"].as_str()), (Some(true), Some("1:1")));
        assert_eq!(sent["animate"].as_bool(), Some(true));

        // No sign-in: nothing is sent.
        assert!(generate(&format!("http://{addr}/api"), " ", &json!({ "prompt": "x" }), "c1", &dir).await.is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
