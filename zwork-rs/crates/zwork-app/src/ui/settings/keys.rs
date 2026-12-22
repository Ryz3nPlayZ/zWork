//! Keyboard shortcuts, for the Settings page and the window that Ctrl+/ opens.

use super::*;

fn kbd(p: &Palette, key: &str) -> AnyElement {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .h(px(22.))
        .min_w(px(22.))
        .px(px(6.))
        .rounded(px(6.))
        .border_1()
        .border_color(p.line)
        .bg(p.paper_sunken)
        .font_family("Consolas")
        .text_size(px(11.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(p.ink_soft)
        .child(key.to_string())
        .into_any_element()
}

fn key_combo(p: &Palette, keys: &[String]) -> AnyElement {
    div()
        .flex()
        .flex_row()
        .flex_none()
        .items_center()
        .gap(px(4.))
        .children(keys.iter().map(|k| kbd(p, k)))
        .into_any_element()
}

/// Every shortcut, grouped. Shared by Settings and the Ctrl+/ window.
pub(crate) fn shortcut_list(p: &Palette) -> AnyElement {
    let mut col = div().flex().flex_col().gap(px(28.)).w_full();
    for (title, rows) in crate::shortcuts::groups() {
        let mut card = settings_card(p);
        for (i, (label, keys)) in rows.iter().enumerate() {
            if i > 0 {
                card = card.child(divider(p));
            }
            card = card.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(16.))
                    .w_full()
                    .py(px(12.))
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.ink)
                            .child(*label),
                    )
                    .child(key_combo(p, keys)),
            );
        }
        col = col.child(group(p, title, None, card));
    }
    col.into_any_element()
}

impl Root {
    pub(super) fn settings_keys(&self) -> AnyElement {
        let p = self.palette;
        div()
            .flex()
            .flex_col()
            .gap(px(28.))
            .w_full()
            .child(panel_header(
                &p,
                "Keyboard shortcuts",
                "Ways to get around zWork without the mouse.",
            ))
            .child(shortcut_list(&p))
            .into_any_element()
    }
}
