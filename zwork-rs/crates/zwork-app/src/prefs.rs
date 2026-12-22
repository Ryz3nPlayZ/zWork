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
    /// The saved file is there but couldn't be read, so nothing may be saved over it.
    #[serde(skip)]
    pub unreadable: bool,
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
            unreadable: false,
        }
    }
}

impl Prefs {
    pub fn load(path: &Path) -> Self {
        let mut tries = 0;
        let bytes = loop {
            match std::fs::read(path) {
                Ok(b) => break b,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Prefs::default(),
                // Another program may hold it for a moment (antivirus on Windows).
                Err(_) if tries < 10 => {
                    tries += 1;
                    std::thread::sleep(std::time::Duration::from_millis(30));
                }
                Err(_) => return Prefs { unreadable: true, ..Prefs::default() },
            }
        };
        serde_json::from_slice(&bytes).map(|p: Prefs| Prefs { look: p.look.clone().sanitized(), ..p }).unwrap_or_else(|_| {
            // Damaged: keep a copy beside it before the defaults replace it.
            let aside = path.with_extension(format!("json.unreadable-{}", chrono::Utc::now().timestamp_millis()));
            Prefs { unreadable: write_private(&aside, &bytes).is_err(), ..Prefs::default() }
        })
    }

    /// Through a temp file and a rename: a save cut short leaves the old file whole.
    pub fn save(&self, path: &Path) {
        if self.unreadable {
            return;
        }
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(text) = serde_json::to_string_pretty(self) {
            let tmp = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4().simple()));
            if write_private(&tmp, text.as_bytes()).and_then(|()| std::fs::rename(&tmp, path)).is_err() {
                let _ = std::fs::remove_file(&tmp);
            }
        }
    }
}

/// A new file only this person can read: it holds their sign-in.
/// On Windows their data folder already is private.
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
    let mut f = opts.open(path)?;
    f.write_all(bytes)?;
    f.sync_all()
}

pub fn prefs_path(data_dir: &Path) -> PathBuf {
    data_dir.join("prefs.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_look_survives_a_restart_and_older_files_get_the_defaults() {
        let dir = std::env::temp_dir().join(format!("zwork-prefs-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = prefs_path(&dir);
        let preset = &crate::appearance::presets()[12];
        let mut prefs = Prefs { scheme: "custom".into(), own_colors: preset.colors.clone(), ..Prefs::default() };
        prefs.look = Look { message_font: "serif".into(), message_size: 18, ..preset.look.clone() };
        prefs.save(&path);
        let back = Prefs::load(&path);
        assert_eq!((back.scheme, back.own_colors, back.look), (prefs.scheme, prefs.own_colors, prefs.look));

        std::fs::write(&path, r#"{"theme":"dark"}"#).unwrap();
        let old = Prefs::load(&path);
        assert_eq!((old.theme.as_str(), old.scheme.as_str(), old.look), ("dark", DEFAULT_SCHEME, Look::default()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_damaged_file_is_kept_and_saves_are_whole_and_private() {
        let dir = std::env::temp_dir().join(format!("zwork-prefs-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = prefs_path(&dir);
        let files = || std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).collect::<Vec<_>>();

        std::fs::write(&path, r#"{"theme":"dark","cloud_tok"#).unwrap();
        let prefs = Prefs::load(&path);
        assert_eq!(prefs.theme, "system");
        prefs.save(&path);
        let kept: Vec<_> = files().into_iter().filter(|p| p.to_string_lossy().contains("unreadable")).collect();
        assert_eq!(std::fs::read_to_string(&kept[0]).unwrap(), r#"{"theme":"dark","cloud_tok"#);
        assert_eq!(files().len(), 2, "no temp file is left behind");
        assert_eq!(Prefs::load(&path).theme, "system");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for f in files() {
                assert_eq!(std::fs::metadata(f).unwrap().permissions().mode() & 0o777, 0o600);
            }
        }

        // Can't be read at all: never replaced.
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        let prefs = Prefs::load(&path);
        std::fs::remove_dir(&path).unwrap();
        std::fs::write(&path, r#"{"theme":"dark"}"#).unwrap();
        prefs.save(&path);
        assert_eq!(Prefs::load(&path).theme, "dark");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
