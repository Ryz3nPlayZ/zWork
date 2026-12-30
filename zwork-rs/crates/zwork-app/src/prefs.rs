//! Small JSON file persisted next to the sidecar's home (app preferences).
//! Replaces the webview's localStorage keys.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Prefs {
    /// "system" | "light" | "dark"
    #[serde(default = "default_theme")]
    pub theme: String,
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
}

fn default_true() -> bool {
    true
}
fn default_theme() -> String {
    "system".into()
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
        }
    }
}

impl Prefs {
    pub fn load(path: &Path) -> Self {
        let mut prefs: Self = std::fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        // Earlier builds saved a hidden "ultrathink" level past Max; that level
        // is gone now, so those installs land on the normal Max ("Ultra") stop.
        if prefs.effort == "ultrathink" {
            prefs.effort = "max".into();
        }
        prefs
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_ultrathink_pref_lands_on_max() {
        let dir = std::env::temp_dir().join(format!("zwork-prefs-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("prefs.json");
        std::fs::write(&path, r#"{"effort":"ultrathink"}"#).unwrap();
        assert_eq!(Prefs::load(&path).effort, "max");
        std::fs::write(&path, r#"{"effort":"high"}"#).unwrap();
        assert_eq!(Prefs::load(&path).effort, "high");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
