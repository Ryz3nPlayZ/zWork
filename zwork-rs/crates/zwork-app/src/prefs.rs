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
    /// Not saved: both follow `security_preset` at start, so "run risky steps
    /// without asking" turned on in Settings ends with the app.
    #[serde(skip)]
    pub plan_mode: bool,
    #[serde(skip)]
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
            show_finance: None,
        }
    }
}

impl Prefs {
    /// The composer's choice. The two flags are what is sent with a message.
    pub fn set_preset(&mut self, preset: &str) {
        self.security_preset = preset.to_string();
        self.plan_mode = preset == "plan";
        self.auto_approve_destructive = preset == "full";
    }

    /// What will really happen, whichever switch set it.
    pub fn mode(&self) -> &str {
        if self.auto_approve_destructive {
            "full"
        } else if self.plan_mode {
            "plan"
        } else if self.security_preset == "edit" {
            "edit"
        } else {
            "ask"
        }
    }

    /// The two switches in Settings. Only one can be on; off goes back to the
    /// composer's choice, or to asking when that was the same thing.
    pub fn switch_mode(&mut self, mode: &str, on: bool) {
        if !on {
            let back = if self.security_preset == mode { "ask".to_string() } else { self.security_preset.clone() };
            return self.set_preset(&back);
        }
        self.plan_mode = mode == "plan";
        self.auto_approve_destructive = mode == "full";
    }

    pub fn load(path: &Path) -> Self {
        let mut prefs: Self = std::fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        let preset = prefs.security_preset.clone();
        prefs.set_preset(&preset);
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
    fn the_composer_says_what_will_really_happen() {
        let mut p = Prefs::default();
        assert_eq!(p.mode(), "ask");
        p.switch_mode("full", true);
        assert!(p.auto_approve_destructive);
        assert_eq!(p.mode(), "full");
        // Planning first and never asking don't go together: the last one wins.
        p.switch_mode("plan", true);
        assert_eq!((p.mode(), p.auto_approve_destructive), ("plan", false));
        p.switch_mode("plan", false);
        assert_eq!(p.mode(), "ask");
        p.set_preset("full");
        p.switch_mode("full", false);
        assert_eq!((p.mode(), p.security_preset.as_str()), ("ask", "ask"));
        p.set_preset("edit");
        assert_eq!((p.mode(), p.auto_approve_destructive), ("edit", false));
    }

    #[test]
    fn never_asking_from_settings_ends_with_the_app_but_the_composer_choice_stays() {
        let path = std::env::temp_dir().join(format!("zwork-prefs-{}.json", uuid::Uuid::new_v4()));
        // What an older version saved.
        std::fs::write(&path, r#"{"auto_approve_destructive":true,"security_preset":"ask"}"#).expect("write");
        assert_eq!(Prefs::load(&path).mode(), "ask");
        let mut p = Prefs::default();
        p.switch_mode("full", true);
        p.save(&path);
        assert_eq!(Prefs::load(&path).mode(), "ask");
        p.set_preset("full");
        p.save(&path);
        assert_eq!(Prefs::load(&path).mode(), "full");
        let _ = std::fs::remove_file(&path);
    }
}
