//! Every keyboard shortcut of the app, and how it is written on screen.
//! One place, so a hint can't disagree with the key that works: Cmd on macOS,
//! Ctrl everywhere else.

use gpui_kit::{Action, KeyBinding};

use crate::app::{
    ActionAllChats, ActionFocusComposer, ActionNewChat, ActionOpenSettings, ActionQuit, ActionSearch, ActionShortcuts,
    ActionToggleSidebar,
};

const MAC: bool = cfg!(target_os = "macos");

pub const NEW_CHAT: &str = "n";
pub const SIDEBAR: &str = "b";
pub const COMPOSER: &str = "l";
pub const SEARCH: &str = "k";
pub const SETTINGS: &str = ",";
pub const SHORTCUTS: &str = "/";
pub const QUIT: &str = "q";
/// Back from a project's sidebar to all chats.
pub const ALL_CHATS: &str = "[";

/// `KeyBinding::new` panics on a key it can't read, so a typo here stops the
/// app from opening at all (the test below reads every one).
pub fn bindings() -> Vec<KeyBinding> {
    fn bind(key: &str, action: impl Action) -> KeyBinding {
        // Leaked on purpose: `new` wants a `'static` name, and these are made once.
        KeyBinding::new(format!("{}-{key}", if MAC { "cmd" } else { "ctrl" }).leak(), action, None)
    }
    vec![
        bind(NEW_CHAT, ActionNewChat),
        bind(SIDEBAR, ActionToggleSidebar),
        bind("shift-b", ActionToggleSidebar),
        bind(COMPOSER, ActionFocusComposer),
        bind(SEARCH, ActionSearch),
        bind(SETTINGS, ActionOpenSettings),
        bind(SHORTCUTS, ActionShortcuts),
        bind(QUIT, ActionQuit),
        bind(ALL_CHATS, ActionAllChats),
    ]
}

/// The keys to press, one per key cap.
pub fn keys(key: &str) -> Vec<String> {
    keys_on(MAC, key)
}

/// The same shortcut inside a line of text or a menu row: "⌘N" or "Ctrl+N".
pub fn hint(key: &str) -> String {
    hint_on(MAC, key)
}

fn keys_on(mac: bool, key: &str) -> Vec<String> {
    vec![if mac { "⌘" } else { "Ctrl" }.into(), key.to_uppercase()]
}

fn hint_on(mac: bool, key: &str) -> String {
    keys_on(mac, key).join(if mac { "" } else { "+" })
}

/// What it does, and its keys.
type Row = (&'static str, Vec<String>);

/// Titled rows, for Settings and the shortcuts window.
pub fn groups() -> Vec<(&'static str, Vec<Row>)> {
    let plain = |k: &[&str]| k.iter().map(|k| k.to_string()).collect::<Vec<_>>();
    vec![
        (
            "Chats",
            vec![
                ("New chat", keys(NEW_CHAT)),
                ("Send message", plain(&["Enter"])),
                ("New line", plain(&["Shift", "Enter"])),
            ],
        ),
        (
            "Navigation",
            vec![
                ("Toggle sidebar", keys(SIDEBAR)),
                ("Go to the message box", keys(COMPOSER)),
                ("Search", keys(SEARCH)),
                ("Open Settings", keys(SETTINGS)),
                ("Keyboard shortcuts", keys(SHORTCUTS)),
            ],
        ),
        (
            "App",
            vec![
                ("Quick control, from any app", plain(&[if MAC { "Cmd" } else { "Ctrl" }, "Shift", "Space"])),
                ("Quit zWork", keys(QUIT)),
            ],
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn every_shortcut_can_be_read() {
        // Named keys like "comma" parse but never match a real key press.
        assert!(bindings().iter().all(|k| k.keystrokes().iter().all(|s| s.key().chars().count() == 1)));
    }

    #[test]
    fn every_shortcut_uses_this_systems_key() {
        for b in bindings() {
            for k in b.keystrokes() {
                assert_eq!((k.modifiers().platform, k.modifiers().control), (MAC, !MAC), "{}", k.key());
            }
        }
    }

    #[test]
    fn hints_name_the_key_of_the_system() {
        assert_eq!(hint_on(false, NEW_CHAT), "Ctrl+N");
        assert_eq!(hint_on(true, NEW_CHAT), "⌘N");
        assert_eq!(hint_on(false, SETTINGS), "Ctrl+,");
        assert_eq!(keys_on(true, SEARCH), ["⌘", "K"]);
    }
}
