//! Files attached to the message being written: read from disk, uploaded
//! through `POST /api/uploads`, then listed in the chat send body.

use std::path::Path;

use base64::Engine;
use serde_json::{json, Value};

/// Biggest file we will attach.
pub const MAX_BYTES: u64 = 25 * 1024 * 1024;
/// Photos wider than this are shrunk so the request stays under the router's size cap.
const MAX_IMAGE_SIDE: u32 = 1600;

/// One chip in the composer.
#[derive(Clone, Debug)]
pub struct Attachment {
    pub id: String,
    pub name: String,
    pub mime: String,
    pub kind: String,
    pub size: u64,
    /// Where the backend saved it. `None` while the upload is still running.
    pub path: Option<String>,
    /// Inline copy of an image, so the model can see it.
    pub data_url: Option<String>,
}

pub fn mime_for(name: &str) -> &'static str {
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "pdf" => "application/pdf",
        "json" => "application/json",
        "md" | "markdown" => "text/markdown",
        "txt" => "text/plain",
        "csv" => "text/csv",
        "html" => "text/html",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        _ => "application/octet-stream",
    }
}

fn is_text(name: &str, mime: &str) -> bool {
    const EXTS: [&str; 17] = [
        "md", "markdown", "txt", "csv", "tsv", "json", "yaml", "yml", "py", "js", "jsx", "ts", "tsx", "html", "css", "xml", "svg",
    ];
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    mime.starts_with("text/") || EXTS.contains(&ext.as_str())
}

/// Shrinks a large photo; small ones and anything we can't decode go through as they are.
fn image_bytes(bytes: Vec<u8>, mime: &str) -> (Vec<u8>, String) {
    let Ok(img) = image::load_from_memory(&bytes) else {
        return (bytes, mime.to_string());
    };
    if img.width().max(img.height()) <= MAX_IMAGE_SIDE {
        return (bytes, mime.to_string());
    }
    let small = img.thumbnail(MAX_IMAGE_SIDE, MAX_IMAGE_SIDE);
    let mut out = std::io::Cursor::new(Vec::new());
    let (fmt, out_mime) = if mime == "image/jpeg" {
        (image::ImageFormat::Jpeg, "image/jpeg")
    } else {
        (image::ImageFormat::Png, "image/png")
    };
    // JPEG has no alpha channel.
    let small = if fmt == image::ImageFormat::Jpeg { image::DynamicImage::ImageRgb8(small.to_rgb8()) } else { small };
    match small.write_to(&mut out, fmt) {
        Ok(()) => (out.into_inner(), out_mime.to_string()),
        Err(_) => (bytes, mime.to_string()),
    }
}

/// Reads `path` and returns the chip plus the body item for `/api/uploads`.
pub fn prepare(path: &Path, id: &str) -> Result<(Attachment, Value), String> {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|n| !n.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| format!("upload-{id}"));
    let size = std::fs::metadata(path).map_err(|_| format!("Couldn't open {name}."))?.len();
    if size > MAX_BYTES {
        return Err(format!("{name} is too big. The limit is 25 MB."));
    }
    let bytes = std::fs::read(path).map_err(|_| format!("Couldn't read {name}."))?;
    let mime = mime_for(&name).to_string();
    let kind = if mime.starts_with("image/") { "image" } else { "file" };
    let mut item = json!({ "client_id": id, "name": name, "mime": mime, "kind": kind });
    let mut data_url = None;
    if is_text(&name, &mime) {
        let text = String::from_utf8(bytes).map_err(|_| format!("{name} isn't a text file."))?;
        item["text_content"] = json!(text);
    } else {
        let (bytes, mime) = if kind == "image" { image_bytes(bytes, &mime) } else { (bytes, mime.clone()) };
        let url = format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes));
        item["data_url"] = json!(url);
        item["mime"] = json!(mime);
        if kind == "image" {
            data_url = Some(url);
        }
    }
    let chip = Attachment { id: id.to_string(), name, mime: item["mime"].as_str().unwrap_or("").to_string(), kind: kind.to_string(), size, path: None, data_url };
    Ok((chip, item))
}

/// Files to attach from a paste: copied files as they are, or a copied picture
/// saved to the temp folder. Empty means paste the text as usual, so text that
/// comes with a picture (Word and browsers put both) stays text.
pub fn pasted_files(item: &gpui_kit::ClipboardItem) -> Vec<std::path::PathBuf> {
    use gpui_kit::{ClipboardEntry, ImageFormat};
    let paths: Vec<std::path::PathBuf> = item
        .entries
        .iter()
        .filter_map(|e| match e {
            ClipboardEntry::ExternalPaths(p) => Some(p.paths().to_vec()),
            _ => None,
        })
        .flatten()
        .collect();
    if !paths.is_empty() {
        return paths;
    }
    let has_text = item.entries.iter().any(|e| matches!(e, ClipboardEntry::String(s) if !s.text().trim().is_empty()));
    let Some(img) = item.entries.iter().find_map(|e| match e {
        ClipboardEntry::Image(i) if !i.bytes.is_empty() => Some(i),
        _ => None,
    }) else {
        return Vec::new();
    };
    if has_text {
        return Vec::new();
    }
    let ext = match img.format {
        ImageFormat::Png => "png",
        ImageFormat::Jpeg => "jpg",
        ImageFormat::Webp => "webp",
        ImageFormat::Gif => "gif",
        ImageFormat::Svg => "svg",
        ImageFormat::Bmp => "bmp",
        ImageFormat::Tiff => "tiff",
        ImageFormat::Ico => "ico",
        ImageFormat::Pnm => "pnm",
    };
    // Pictures the model can't read as images (a Windows screenshot is often BMP) go as PNG.
    let mut bytes = std::borrow::Cow::Borrowed(&img.bytes);
    let mut ext = ext;
    if !matches!(img.format, ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::Gif | ImageFormat::Webp | ImageFormat::Svg) {
        let mut out = std::io::Cursor::new(Vec::new());
        if image::load_from_memory(&img.bytes).is_ok_and(|i| i.write_to(&mut out, image::ImageFormat::Png).is_ok()) {
            bytes = std::borrow::Cow::Owned(out.into_inner());
            ext = "png";
        }
    }
    // shortcut: the temp folder isn't cleaned up; the OS clears it, upgrade if pastes pile up.
    let dir = std::env::temp_dir().join(format!("zwork-paste-{}", uuid::Uuid::new_v4().simple()));
    let path = dir.join(format!("Pasted image {}.{ext}", chrono::Local::now().format("%-I.%M.%S %p")));
    match std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&path, &*bytes)) {
        Ok(()) => vec![path],
        Err(_) => Vec::new(),
    }
}

/// The `attachments` list for the chat send body: only files that finished uploading.
pub fn send_list(atts: &[Attachment]) -> Vec<Value> {
    atts.iter()
        .filter_map(|a| {
            let path = a.path.as_ref()?;
            let mut v = json!({
                "client_id": a.id, "name": a.name, "path": path,
                "mime": a.mime, "kind": a.kind, "size": a.size,
            });
            if let Some(d) = &a.data_url {
                v["data_url"] = json!(d);
            }
            Some(v)
        })
        .collect()
}

/// Shows the files in the sent bubble, the way the composer always has.
pub fn with_names(text: &str, atts: &[Attachment]) -> String {
    let mut out = text.to_string();
    for a in atts.iter().filter(|a| a.path.is_some()) {
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&format!("[Attached: {}]", a.name));
    }
    out
}

/// Takes the `[Attached: x]` display lines out of a sent message's text.
pub fn strip_names(text: &str) -> String {
    let kept: Vec<&str> = text
        .lines()
        .filter(|l| !(l.starts_with("[Attached: ") && l.ends_with(']')))
        .collect();
    kept.join("\n").trim().to_string()
}

/// What Retry sends: the real text and files of the last send when known,
/// otherwise the shown text without its `[Attached: x]` lines (and no files).
pub fn retry_parts(last: Option<&(String, Vec<Attachment>)>, shown: &str) -> (String, Vec<Attachment>) {
    match last {
        Some((text, atts)) => (text.clone(), atts.clone()),
        None => (strip_names(shown), Vec::new()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn att(id: &str, path: Option<&str>) -> Attachment {
        Attachment { id: id.into(), name: format!("{id}.csv"), mime: "text/csv".into(), kind: "file".into(), size: 3, path: path.map(Into::into), data_url: None }
    }

    #[test]
    fn a_pasted_picture_becomes_a_file_but_text_stays_text() {
        let png = gpui_kit::Image { format: gpui_kit::ImageFormat::Png, bytes: vec![137, 80, 78, 71], id: 1 };
        let got = pasted_files(&gpui_kit::ClipboardItem::new_image(&png));
        assert_eq!(got.len(), 1);
        assert!(got[0].extension().is_some_and(|e| e == "png"));
        assert_eq!(std::fs::read(&got[0]).unwrap(), vec![137, 80, 78, 71]);
        let _ = std::fs::remove_dir_all(got[0].parent().unwrap());
        // Text with a picture (Word, browsers) pastes as text.
        let mut both = gpui_kit::ClipboardItem::new_string("Hello".into());
        both.entries.push(gpui_kit::ClipboardEntry::Image(png));
        assert!(pasted_files(&both).is_empty());
        assert!(pasted_files(&gpui_kit::ClipboardItem::new_string("Hi".into())).is_empty());
        // A BMP is sent as PNG, so the model sees a picture.
        let mut bmp = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(2, 2).write_to(&mut bmp, image::ImageFormat::Bmp).unwrap();
        let got = pasted_files(&gpui_kit::ClipboardItem::new_image(&gpui_kit::Image { format: gpui_kit::ImageFormat::Bmp, bytes: bmp.into_inner(), id: 2 }));
        assert!(got[0].extension().is_some_and(|e| e == "png"));
        assert!(image::load_from_memory_with_format(&std::fs::read(&got[0]).unwrap(), image::ImageFormat::Png).is_ok());
        let _ = std::fs::remove_dir_all(got[0].parent().unwrap());
        let files = gpui_kit::ClipboardItem { entries: vec![gpui_kit::ClipboardEntry::ExternalPaths(gpui_kit::ExternalPaths(vec!["/tmp/a.pdf".into()].into()))] };
        assert_eq!(pasted_files(&files), vec![std::path::PathBuf::from("/tmp/a.pdf")]);
    }

    #[test]
    fn send_list_skips_unfinished_uploads() {
        let l = send_list(&[att("a", Some("/u/a.csv")), att("b", None)]);
        assert_eq!(l.len(), 1);
        assert_eq!(l[0]["path"], "/u/a.csv");
        assert_eq!(l[0]["client_id"], "a");
        assert_eq!(l[0]["kind"], "file");
    }

    #[test]
    fn names_follow_the_text() {
        assert_eq!(with_names("hi", &[att("a", Some("/p"))]), "hi\n[Attached: a.csv]");
        assert_eq!(with_names("", &[att("a", Some("/p"))]), "[Attached: a.csv]");
    }

    #[test]
    fn text_files_go_as_text_and_others_as_data_url() {
        let dir = std::env::temp_dir().join(format!("zw_att_{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let t = dir.join("a.csv");
        std::fs::write(&t, "x,y\n1,2").unwrap();
        let (chip, item) = prepare(&t, "id1").unwrap();
        assert_eq!(item["text_content"], "x,y\n1,2");
        assert_eq!(chip.kind, "file");
        let b = dir.join("b.pdf");
        std::fs::write(&b, [1u8, 2, 3]).unwrap();
        let (_, item) = prepare(&b, "id2").unwrap();
        assert!(item["data_url"].as_str().unwrap().starts_with("data:application/pdf;base64,"));
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn retry_sends_the_real_text_and_same_files() {
        let sent = ("summarise".to_string(), vec![att("a", Some("/u/a.csv"))]);
        let (text, atts) = retry_parts(Some(&sent), "summarise\n[Attached: a.csv]");
        assert_eq!(text, "summarise");
        assert_eq!(atts.len(), 1);
        assert_eq!(atts[0].path.as_deref(), Some("/u/a.csv"));
    }

    #[test]
    fn retry_without_a_record_drops_the_display_lines() {
        let (text, atts) = retry_parts(None, "summarise\n[Attached: a.csv]");
        assert_eq!(text, "summarise");
        assert!(atts.is_empty());
        assert_eq!(strip_names("[Attached: a.csv]"), "");
    }
}
