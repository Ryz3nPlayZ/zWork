//! "Report a problem" (Help) and "Report this reply" (the thumbs-down under it):
//! one short form that tells the zWork team, then shows the report's code.

use std::cell::RefCell;
use std::sync::Mutex;

use gpui_kit::gpui::prelude::*;
use gpui_kit::gpui::{div, px, AnyElement, Context, Entity, Focusable, FontWeight, Window};
use gpui_kit::component::input::TextareaState;
use serde_json::json;

use super::page;
use crate::app::{api_error_text, Root};

#[derive(Default)]
struct Form {
    /// The reply and the model that wrote it; None reports a problem with zWork.
    reply: Option<(String, String)>,
    reason: &'static str,
    sending: bool,
    code: Option<String>,
    error: Option<String>,
}

static FORM: Mutex<Option<Form>> = Mutex::new(None);

thread_local! {
    static NOTE: RefCell<Option<Entity<TextareaState>>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut Form) -> R) -> Option<R> {
    FORM.lock().unwrap_or_else(|e| e.into_inner()).as_mut().map(f)
}

impl Root {
    /// Opens the form about one reply (its text and model), or about zWork itself.
    pub(crate) fn report_open(&mut self, reply: Option<(String, String)>, window: &mut Window, cx: &mut Context<Self>) {
        let note = NOTE.with(|n| n.borrow().clone()).unwrap_or_else(|| {
            let note = cx.new(|cx| TextareaState::new(window, cx));
            cx.observe(&note, |_, _, cx| cx.notify()).detach();
            NOTE.with(|n| *n.borrow_mut() = Some(note.clone()));
            note
        });
        let ask = if reply.is_some() { "What should we know?" } else { "What were you doing, and what happened instead?" };
        note.update(cx, |n, cx| {
            n.set_value("", window, cx);
            n.set_placeholder(ask, window, cx);
        });
        *FORM.lock().unwrap_or_else(|e| e.into_inner()) = Some(Form { reply, reason: "harmful", ..Default::default() });
        cx.notify();
    }

    /// Closes the form, unless it is sending. False when it wasn't open.
    pub(crate) fn report_close(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(sending) = with(|f| f.sending) else { return false };
        if !sending {
            *FORM.lock().unwrap_or_else(|e| e.into_inner()) = None;
            cx.notify();
        }
        true
    }

    fn report_send(&mut self, note: String, cx: &mut Context<Self>) {
        let Some((path, body)) = with(|f| {
            f.sending = true;
            f.error = None;
            match &f.reply {
                Some((reply, model)) => ("/api/replies/report", json!({ "reason": f.reason, "note": note, "reply": reply, "model": model })),
                None => ("/api/logs/send", json!({ "note": note })),
            }
        }) else {
            return;
        };
        self.extras_run(cx, move |api, _ping| async move {
            let r = api.post(path, body).await;
            with(|f| {
                f.sending = false;
                match r {
                    Ok(v) => match v.get("code").and_then(|c| c.as_str()) {
                        Some(code) => f.code = Some(code.to_string()),
                        None => f.error = Some("Couldn't send the report. Try again.".into()),
                    },
                    Err(e) => f.error = Some(api_error_text(&e)),
                }
            });
        });
        cx.notify();
    }

    pub(super) fn render_report(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.palette;
        let (is_reply, reason, sending, code, error) = with(|f| (f.reply.is_some(), f.reason, f.sending, f.code.clone(), f.error.clone()))?;
        let close = page::act(|this, _, cx| {
            this.report_close(cx);
        });
        let text = |s: String| div().text_size(px(13.)).line_height(px(20.)).text_color(p.ink_soft).child(s);
        if let Some(code) = code {
            let d = page::Dialog { id: "report_sent", title: "Report sent".into(), width: 420., scrim_closes: true, close: close.clone(), field: None };
            let body = div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(text("Thanks. The zWork team can now read it. This is its code, in case you want to ask about it:".into()))
                .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).text_color(p.ink).child(super::selectable_text::SelectableRichText::new("report_code", code)));
            return Some(self.dialog(d, body, window, cx, |first, window, cx| {
                vec![page::button("report_done", "Done", page::Kind::Primary).focus(first).on(&p, window, cx, move |this, w, cx| close(this, w, cx))]
            }));
        }
        let field = NOTE.with(|n| n.borrow().clone())?;
        let note = field.read(cx).value().trim().to_string();
        let (title, what) = if is_reply {
            ("Report this reply", "Sends this reply and your note to the zWork team. Your question and the rest of the chat stay here.")
        } else {
            ("Report a problem", "Sends your note and zWork's error logs to the zWork team. Your messages, replies, files and keys are left out.")
        };
        let mut body = div().flex().flex_col().gap(px(16.)).w_full().pb(px(4.)).child(text(what.into()));
        if is_reply {
            let reasons = [("harmful", "Harmful", None), ("wrong", "Wrong", None), ("other", "Something else", None)];
            let pick = super::views::segmented("report_reason", &reasons, &reason, &p, cx, |_, v, _, cx| {
                with(|f| f.reason = v);
                cx.notify();
            });
            body = body.child(page::labelled(&p, "What's wrong with it?", div().flex().child(pick), None));
        }
        let label = if is_reply { "Note (optional)" } else { "What went wrong?" };
        body = body.child(page::labelled(&p, label, page::text_area(&field, 84., &p, window, cx), None));
        if let Some(e) = error {
            body = body.child(super::settings::connectors::error_line(&p, e));
        }
        let d = page::Dialog {
            id: "report_form",
            title: title.into(),
            width: 460.,
            // A click beside it would throw away what was typed.
            scrim_closes: note.is_empty(),
            close: close.clone(),
            field: Some(field.read(cx).focus_handle(cx)),
        };
        Some(self.dialog(d, body, window, cx, |_, window, cx| {
            vec![
                page::button("report_cancel", "Cancel", page::Kind::Secondary).disabled(sending).on(&p, window, cx, move |this, w, cx| close(this, w, cx)),
                page::button("report_send", if sending { "Sending" } else { "Send report" }, page::Kind::Primary)
                    .disabled(sending || (!is_reply && note.is_empty()))
                    .on(&p, window, cx, move |this, _, cx| this.report_send(note.clone(), cx)),
            ]
        }))
    }
}
