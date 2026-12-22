//! Small JSON file persisted next to the sidecar's home (app preferences).
//! Replaces the webview's localStorage keys.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::appearance::{Look, ThemeColors, DEFAULT_SCHEME};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Prefs {
    /// "system" | "light" | "dark"
    #[serde(default = "default_theme")]
    pub theme: String,
    /// A palette id from `appearance.rs`, or "custom" for `own_colors`.
    #[serde(default = "default_scheme")]
    pub scheme: String,
    #[serde(default)]
    pub own_colors: ThemeColors,
    #[serde(default)]
    pub look: Look,
    #[serde(default)]
    pub cloud_token: String,
    #[serde(default)]
    pub cloud_user: Option<Value>,
    /// User chose to use the app without a zWork cloud account.
    #[serde(default)]
    pub local_mode: bool,
    #[serde(default = "default_true")]
    pub sidebar_open: bool,
    #[serde(default)]
    pub model: String,
    #[serde(default = "default_effort")]
    pub effort: String,
    #[serde(default)]
    pub web_search: bool,
    #[serde(default)]
    pub plan_mode: bool,
    #[serde(default)]
    pub auto_approve_destructive: bool,
    #[serde(default = "default_preset")]
    pub security_preset: String,
    #[serde(default)]
    pub onboarding_done: bool,
    /// Last dismissed update version (informational, mirrors the web app key).
    #[serde(default)]
    pub dismissed_update: String,
    /// Chosen dictation microphone name; empty = system default input device.
    #[serde(default)]
    pub microphone: String,
    /// Path to the user's custom profile picture (copied into app data).
    #[serde(default)]
    pub avatar_path: String,
    /// Show a desktop notification when a chat or Mote reply finishes in the
    /// background (the chat isn't the one on screen).
    #[serde(default = "default_true")]
    pub notifications: bool,
    /// Finance in the sidebar: None = shown once a Finance chat exists (React's default).
    #[serde(default)]
    pub show_finance: Option<bool>,
}

fn default_true() -> bool {
    true
}
fn default_theme() -> String {
    "system".into()
}
fn default_scheme() -> String {
    DEFAULT_SCHEME.into()
}
fn default_effort() -> String {
    "medium".into()
}
fn default_preset() -> String {
    "ask".into()
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs {
            theme: default_theme(),
            scheme: default_scheme(),
            own_colors: ThemeColors::default(),
            look: Look::default(),
            cloud_token: String::new(),
            cloud_user: None,
            local_mode: false,
            sidebar_open: true,
            model: String::new(),
            effort: default_effort(),
            web_search: false,
            plan_mode: false,
            auto_approve_destructive: false,
            security_preset: default_preset(),
            onboarding_done: false,
            dismissed_update: String::new(),
            microphone: String::new(),
            avatar_path: String::new(),
            notifications: true,
            show_finance: None,
        }
    }
}

impl Prefs {
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .map(|p: Prefs| Prefs { look: p.look.clone().sanitized(), ..p })
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(text) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(path, text);
        }
    }
}

pub fn prefs_path(data_dir: &Path) -> PathBuf {
    data_dir.join("prefs.json")
}
