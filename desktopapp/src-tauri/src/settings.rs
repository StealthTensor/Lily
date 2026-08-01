//! Persistence for user settings.
//!
//! The Groq API key lives in the OS keyring (Secret Service / KWallet on KDE,
//! Keychain on macOS, Credential Manager on Windows) and is never handed to the
//! webview. Everything else is non-sensitive and lives in a plain JSON file
//! next to the app data.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use tauri::{AppHandle, Manager, Runtime};

const KEYRING_SERVICE: &str = "com.stealthtensor.lily";
const KEYRING_USER: &str = "groq-api-key";

/// Non-secret preferences, safe to store in cleartext.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    /// ISO-639-1 code passed to Whisper. `None` lets Whisper auto-detect,
    /// which is the right default for users who mix languages mid-sentence.
    pub language: Option<String>,
    /// Model used for the /grill and /cmd rewrite passes.
    pub enhance_model: String,
    /// Free-text description of how the user writes, folded into the rewrite
    /// prompts. Blueprint calls this tone correction from a user profile.
    /// Empty means "do not impose a voice", which is the safer default.
    pub tone_profile: String,
    /// Paste the result into the focused window instead of only copying it.
    pub auto_paste: bool,
    /// Distraction limits. Off until the user opts in.
    pub focus: crate::focus::FocusSettings,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            language: None,
            enhance_model: "llama-3.3-70b-versatile".to_string(),
            tone_profile: String::new(),
            auto_paste: true,
            focus: crate::focus::FocusSettings::default(),
        }
    }
}

fn entry() -> Result<keyring::v1::Entry, String> {
    keyring::v1::Entry::new(KEYRING_SERVICE, KEYRING_USER)
        .map_err(|e| format!("keyring unavailable: {e}"))
}

/// Reads the API key from a context that must not block.
///
/// The keyring talks to the Secret Service over D-Bus, which is synchronous and
/// can stall indefinitely if the wallet is locked and its unlock prompt goes
/// unanswered. Called directly from an async command that would wedge the tokio
/// worker and leave the request pending forever, with the UI stuck on a
/// spinner, so it is pushed onto the blocking pool instead.
pub async fn api_key_async() -> Result<String, String> {
    tokio::task::spawn_blocking(api_key)
        .await
        .map_err(|e| format!("keyring lookup failed: {e}"))?
}

/// Reads the API key for internal use. Never exposed as a Tauri command, so the
/// key cannot be pulled back out through the frontend.
pub fn api_key() -> Result<String, String> {
    match entry()?.get_password() {
        Ok(key) if !key.trim().is_empty() => Ok(key),
        Ok(_) | Err(keyring::v1::Error::NoEntry) => {
            Err("No Groq API key set. Open settings and add one.".to_string())
        }
        Err(e) => Err(format!("could not read API key: {e}")),
    }
}

pub fn set_api_key(key: &str) -> Result<(), String> {
    let key = key.trim();
    if key.is_empty() {
        return clear_api_key();
    }
    entry()?
        .set_password(key)
        .map_err(|e| format!("could not save API key: {e}"))
}

pub fn clear_api_key() -> Result<(), String> {
    match entry()?.delete_credential() {
        Ok(()) | Err(keyring::v1::Error::NoEntry) => Ok(()),
        Err(e) => Err(format!("could not clear API key: {e}")),
    }
}

pub fn has_api_key() -> bool {
    api_key().is_ok()
}

fn prefs_path<R: Runtime>(app: &AppHandle<R>) -> Result<PathBuf, String> {
    let dir = app.path().app_config_dir().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.join("preferences.json"))
}

pub fn load_prefs<R: Runtime>(app: &AppHandle<R>) -> Preferences {
    // A corrupt or missing file must not stop the app from starting; falling
    // back to defaults is always safe here because nothing in Preferences is
    // security-relevant.
    prefs_path(app)
        .and_then(|p| std::fs::read_to_string(p).map_err(|e| e.to_string()))
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

pub fn save_prefs<R: Runtime>(app: &AppHandle<R>, prefs: &Preferences) -> Result<(), String> {
    let path = prefs_path(app)?;
    let raw = serde_json::to_string_pretty(prefs).map_err(|e| e.to_string())?;
    std::fs::write(path, raw).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Touches the real OS keyring, so it is ignored by default: on a headless
    /// machine there is no Secret Service to talk to. Run it on a desktop
    /// session with `cargo test -- --ignored` to verify the backend works.
    #[test]
    #[ignore]
    fn api_key_round_trips_through_the_os_keyring() {
        clear_api_key().expect("clear should succeed even when nothing is stored");
        assert!(!has_api_key(), "key should be absent after clearing");

        set_api_key("gsk-test-value").expect("set");
        assert_eq!(api_key().expect("get"), "gsk-test-value");
        assert!(has_api_key());

        // Blank input is treated as "remove the key", not as a key of "".
        set_api_key("   ").expect("blank set");
        assert!(!has_api_key(), "blank key should clear rather than store");

        clear_api_key().expect("final clear");
    }

    #[test]
    fn default_preferences_let_whisper_autodetect_language() {
        let prefs = Preferences::default();
        assert_eq!(prefs.language, None);
        assert!(prefs.auto_paste);
    }
}
