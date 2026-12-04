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
    /// Bearer token required by the remote control API (generated on first run).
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

/// Folder holding preferences, the license activation and autosaves.
pub fn config_dir() -> PathBuf {
    user_preferences_path()
        .parent()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Folder holding the crash-recovery autosave.
pub fn autosave_dir() -> PathBuf {
    user_preferences_path()
        .parent()
        .map(|p| p.join("autosave"))
        .unwrap_or_else(|| std::env::temp_dir().join("zenocast-autosave"))
}

impl UserPreferences {
    /// Loads preferences from disk (defaults when missing or unreadable), fills in the
    /// stream key from the OS credential store and makes sure an API token exists.
    pub fn load() -> Self {
        let path = user_preferences_path();
        let mut prefs = std::fs::read_to_string(&path)
            .ok()
            .and_then(|c| serde_json::from_str::<UserPreferences>(&c).ok())
            .unwrap_or_default();
        let mut resave = false;
        if prefs.remote_api_token.trim().is_empty() {
            prefs.remote_api_token = generate_token();
            resave = true;
        }
        if cfg!(windows) {
            if prefs.stream_key.is_empty() {
                prefs.stream_key = PlatformCredentialManager::get_credential(STREAM_KEY_TARGET)
                    .ok()
                    .flatten()
                    .unwrap_or_default();
            } else {
                resave = true; // move a key stored by an older version into the vault
            }
        }
        if resave {
            prefs.save();
        }
        prefs
    }

    /// Persists preferences. The file is owner-only; on Windows the stream key goes to the
    /// Credential Manager instead of the file.
    pub fn save(&self) {
        let mut on_disk = self.clone();
        if cfg!(windows) {
            let stored = if self.stream_key.is_empty() {
                PlatformCredentialManager::delete_credential(STREAM_KEY_TARGET).map(|_| ())
            } else {
                PlatformCredentialManager::set_credential(
                    STREAM_KEY_TARGET,
                    "zenocast",
                    &self.stream_key,
                )
            };
            match stored {
                Ok(()) => on_disk.stream_key.clear(),
                Err(e) => tracing::warn!("Stream key kept in preferences file: {e}"),
            }
        }
        match serde_json::to_vec_pretty(&on_disk) {
            Ok(json) => {
                if let Err(e) = write_private_file(&user_preferences_path(), &json) {
                    tracing::warn!("Could not save preferences: {e}");
                }
            }
            Err(e) => tracing::warn!("Could not serialise preferences: {e}"),
        }
    }
}

/// Credential Manager entry holding the stream key (Windows).
const STREAM_KEY_TARGET: &str = "Zenocast/stream_key";

use zeno_platform::PlatformCredentialManager;

/// 256-bit random token for the remote control API.
pub fn generate_token() -> String {
    let a = uuid::Uuid::new_v4().simple().to_string();
    let b = uuid::Uuid::new_v4().simple().to_string();
    format!("{a}{b}")
}

/// Writes `data` so only the current user can read it (0600 file in a 0700 folder on
/// Unix; the per-user profile folder on Windows), replacing the file atomically.
pub fn write_private_file(path: &std::path::Path, data: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
        }
    }
    zeno_license::write_private(path, data)
}
