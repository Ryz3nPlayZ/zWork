//! "Export to Word" / "Export to PDF" in the sidebar's chat row menu.

use base64::Engine;
use gpui_kit::Context;
use serde_json::Value;

use crate::api::Api;
use crate::app::{api_error_text, AppEvent, Root};
use crate::model::{Role, UiChat};
use crate::runtime::runtime;
use crate::ui::artifact::{sanitize_file_name, save_to_downloads};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ExportFormat {
    Word,
    Pdf,
}

impl ExportFormat {
    fn ext(self) -> &'static str {
        match self {
            Self::Word => "docx",
            Self::Pdf => "pdf",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Word => "Word file",
            Self::Pdf => "PDF",
        }
    }

    /// First bytes of a real file (a .docx is a zip).
    fn magic(self) -> &'static [u8] {
        match self {
            Self::Word => b"PK\x03\x04",
            Self::Pdf => b"%PDF",
        }
    }
}

impl Root {
    pub(crate) fn export_chat(&mut self, id: &str, format: ExportFormat, cx: &mut Context<Self>) {
        let key = self.resolve_chat_key(id);
        let id = self.chats.get(&key).and_then(|c| c.server_id.clone()).unwrap_or(key);
        let (api, tx) = (self.api.clone(), self.tx.clone());
        self.toast(format!("Making your {}…", format.label()));
        runtime().spawn(async move {
            let msg = run_export(&api, &id, format).await.unwrap_or_else(|e| e);
            let _ = tx.send(AppEvent::Toast(msg)).await;
        });
        cx.notify();
    }
}

/// Always reads the saved chat: the row may not be open, or only partly loaded.
async fn run_export(api: &Api, id: &str, format: ExportFormat) -> Result<String, String> {
    let saved = api.get_chat(id).await.map_err(|e| format!("Couldn't open that chat: {}", api_error_text(&e)))?;
    // A chat that isn't there also answers HTTP 200, without messages.
    if !saved.get("messages").is_some_and(Value::is_array) {
        return Err("Couldn't find that chat. If it's brand new, try again in a moment.".into());
    }
    let chat = UiChat::from_json(&saved);
    let title = chat.display_title();
    let content = conversation_markdown(&chat);
    if content.is_empty() {
        return Err("There's nothing in that chat to export yet.".into());
    }
    // One line: a line break would break the converter's script.
    let heading = title.split_whitespace().collect::<Vec<_>>().join(" ");
    let (answer, missing) = api
        .export_document(format.ext(), &heading, &content)
        .await
        .map_err(|e| format!("Couldn't make the {}: {}", format.label(), api_error_text(&e)))?;
    let bytes = exported_bytes(&answer, format)?;
    if mostly_missing(missing, &heading, &content) {
        return Err("A PDF can't show most of the text in that chat. Use Export to Word instead.".into());
    }
    let path = save_to_downloads(&export_file_name(&title, format), &bytes)
        .map_err(|e| format!("Couldn't save the {}: {e}", format.label()))?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    Ok(if missing > 0 {
        format!("Saved {name} to Downloads, but some characters couldn't be shown. Export to Word keeps them.")
    } else {
        format!("Saved {name} to Downloads")
    })
}

/// More than half, not "nearly all": the digits, web links and formatting marks in a
/// Chinese chat do show, so it never gets close to 100%. Our own speaker labels don't count.
fn mostly_missing(missing: usize, title: &str, content: &str) -> bool {
    let said = content.lines().filter(|l| !matches!(*l, "**You**" | "**zWork**"));
    let total = said.chain([title]).flat_map(str::chars).filter(|c| !c.is_whitespace()).count();
    missing * 2 > total
}

/// Only what was said: no thinking, tool steps or errors. The converter prints the title.
fn conversation_markdown(chat: &UiChat) -> String {
    let mut out = String::new();
    let mut last = None;
    for m in &chat.messages {
        let who = match m.role {
            Role::User => "You",
            Role::Assistant => "zWork",
            Role::System => continue,
        };
        let text = m.text.trim();
        if text.is_empty() {
            continue;
        }
        if last != Some(who) {
            out.push_str(&format!("**{who}**\n\n"));
            last = Some(who);
        }
        out.push_str(text);
        out.push_str("\n\n");
    }
    out
}

/// The converter answers HTTP 200 even when it failed, with `error` instead of
/// `data`, so only bytes that start like the real format count.
fn exported_bytes(answer: &Value, format: ExportFormat) -> Result<Vec<u8>, String> {
    if let Some(bytes) = answer
        .get("data")
        .and_then(Value::as_str)
        .and_then(|d| d.split_once(";base64,"))
        .and_then(|(_, b64)| base64::engine::general_purpose::STANDARD.decode(b64).ok())
        .filter(|b| b.starts_with(format.magic()))
    {
        return Ok(bytes);
    }
    let error = answer.get("error").and_then(Value::as_str).unwrap_or_default();
    // No Python, the Mac and Windows stand-ins for it, or no document library.
    let not_ready = ["Failed to run python", "No module named", "xcode-select", "xcrun", "Python was not found"];
    if not_ready.iter().any(|m| error.contains(m)) {
        return Err("zWork's document tools aren't ready yet. Stay online with zWork open for a few minutes, then try again.".into());
    }
    Err(match format {
        ExportFormat::Word => "Couldn't turn that chat into a Word file.".into(),
        ExportFormat::Pdf => "Couldn't turn that chat into a PDF. Try Export to Word instead.".into(),
    })
}

fn export_file_name(title: &str, format: ExportFormat) -> String {
    let stem: String = if title.chars().any(char::is_alphanumeric) {
        sanitize_file_name(title).chars().take(80).collect()
    } else {
        "Chat".into()
    };
    format!("{}.{}", stem.trim_end(), format.ext())
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;
    use serde_json::json;

    fn answer(bytes: &[u8]) -> Value {
        json!({ "data": format!("data:x/y;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)) })
    }

    #[test]
    fn only_real_files_are_accepted() {
        assert!(exported_bytes(&answer(b"PK\x03\x04rest"), ExportFormat::Word).is_ok());
        assert!(exported_bytes(&answer(b"%PDF-1.3"), ExportFormat::Pdf).is_ok());
        assert!(exported_bytes(&answer(b"%PDF-1.3"), ExportFormat::Word).is_err());
        assert!(exported_bytes(&answer(b"Traceback"), ExportFormat::Pdf).is_err());
        assert!(exported_bytes(&answer(b""), ExportFormat::Pdf).is_err());
        assert!(exported_bytes(&json!({ "data": "PK" }), ExportFormat::Word).is_err());
        assert!(exported_bytes(&Value::Null, ExportFormat::Word).is_err());
    }

    #[test]
    fn a_pdf_without_most_of_its_text_is_refused() {
        assert!(!mostly_missing(0, "Trip", "**You**\n\nhello\n\n"));
        assert!(!mostly_missing(1, "Trip", "**You**\n\nhi 🎉\n\n"));
        // The labels are longer than what was said, and mustn't hide that it's all missing.
        assert!(mostly_missing(6, "你好", "**You**\n\n你好\n\n**zWork**\n\n你好\n\n"));
        // An untitled chat, with a number that does show.
        assert!(mostly_missing(12, "New chat", "**You**\n\n周末去哪里玩\n\n**zWork**\n\n去海边玩2天吧\n\n"));
    }

    #[test]
    fn only_the_conversation_is_exported() {
        let chat = UiChat::from_json(&json!({ "id": "c", "title": "T", "messages": [
            { "id": "1", "role": "user", "content": "hi" },
            { "id": "2", "role": "assistant", "content": [
                { "type": "thinking", "thinking": "SECRET" },
                { "type": "tool_use", "id": "t", "name": "bash", "input": {} },
                { "type": "text", "text": "hello" },
            ] },
            { "id": "3", "role": "assistant", "content": "more" },
        ] }));
        assert_eq!(conversation_markdown(&chat), "**You**\n\nhi\n\n**zWork**\n\nhello\n\nmore\n\n");
    }

    #[test]
    fn errors_are_plain_words() {
        for raw in [
            "Failed to run python: No such file or directory (os error 2)",
            "Traceback (most recent call last):\nModuleNotFoundError: No module named 'docx'",
        ] {
            let msg = exported_bytes(&json!({ "error": raw }), ExportFormat::Word).unwrap_err();
            assert!(msg.contains("aren't ready yet"), "{msg}");
        }
        let msg = exported_bytes(&json!({ "error": "Traceback: FPDFException" }), ExportFormat::Pdf).unwrap_err();
        assert_eq!(msg, "Couldn't turn that chat into a PDF. Try Export to Word instead.");
    }

    #[test]
    fn file_names_are_safe() {
        assert_eq!(export_file_name("Q3: plan/budget?", ExportFormat::Word), "Q3- plan-budget-.docx");
        assert_eq!(export_file_name("v1.2 notes", ExportFormat::Pdf), "v1.2 notes.pdf");
        assert_eq!(export_file_name("...", ExportFormat::Pdf), "Chat.pdf");
        assert_eq!(export_file_name(&"é".repeat(300), ExportFormat::Pdf).chars().count(), 84);
    }
}
