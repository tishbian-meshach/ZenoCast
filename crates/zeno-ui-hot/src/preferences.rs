//! User preferences persistence (per-install settings, not saved in .arxproj).

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Persisted user preferences across sessions.
///
/// Machine-specific and secret values live here rather than in the shareable project file.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct UserPreferences {
    /// Whether Studio Mode (dual monitors with Preview/Program split) is enabled.
    /// Defaults to false (Normal Mode with single Program monitor, matching OBS Studio).
    pub studio_mode: bool,
    /// Stream key for the configured service (never written into projects).
    pub stream_key: String,
    /// Run the remote control HTTP/WebSocket API.
    pub remote_api_enabled: bool,
    /// Port for the remote control API (bound to 127.0.0.1).
    pub remote_api_port: u16,
    /// Optional bearer token required by the remote control API.
    pub remote_api_token: String,
    /// Project reopened on launch.
    pub last_project: Option<PathBuf>,
}

impl Default for UserPreferences {
    fn default() -> Self {
        Self {
            studio_mode: false,
            stream_key: String::new(),
            remote_api_enabled: true,
            remote_api_port: 4466,
            remote_api_token: String::new(),
            last_project: None,
        }
    }
}

/// Returns the configuration file path for user preferences.
pub fn user_preferences_path() -> PathBuf {
    if let Ok(dir) = std::env::var("ZENOCAST_CONFIG_DIR") {
        return PathBuf::from(dir).join("preferences.json");
    }
    #[cfg(target_os = "windows")]
    if let Ok(appdata) = std::env::var("APPDATA") {
        return PathBuf::from(appdata)
            .join("Zenocast")
            .join("preferences.json");
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home)
            .join(".zenocast")
            .join("preferences.json");
    }
    PathBuf::from(".zenocast_preferences.json")
}

/// Folder holding the crash-recovery autosave.
pub fn autosave_dir() -> PathBuf {
    user_preferences_path()
        .parent()
        .map(|p| p.join("autosave"))
        .unwrap_or_else(|| std::env::temp_dir().join("zenocast-autosave"))
}

impl UserPreferences {
    /// Loads preferences from disk, returning Default if file does not exist or fails to parse.
    pub fn load() -> Self {
        let path = user_preferences_path();
        if let Ok(content) = std::fs::read_to_string(&path) {
            if let Ok(prefs) = serde_json::from_str::<UserPreferences>(&content) {
                return prefs;
            }
        }
        Self::default()
    }

    /// Persists preferences to disk.
    pub fn save(&self) {
        let path = user_preferences_path();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(&path, json);
        }
    }
}
