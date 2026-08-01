//! Pasting the result into whatever window the user was working in.
//!
//! Wayland deliberately gives no way to synthesise input into another client,
//! so this shells out to ydotool, which injects events through the kernel's
//! uinput device and therefore works regardless of compositor.
//!
//! We paste with Ctrl+V against the clipboard rather than typing the text out.
//! Typing goes through the active keyboard layout, so anything outside the
//! user's layout -- Telugu output, em dashes, accented characters -- comes out
//! wrong or not at all. Ctrl+V is layout independent.

use std::process::Stdio;
use std::time::Duration;
use tokio::process::Command;

/// Time for the compositor to move focus back to the previously active window
/// after the overlay hides. Too short and Ctrl+V lands on the overlay itself.
const REFOCUS_DELAY: Duration = Duration::from_millis(150);

/// ydotool changed its `key` syntax in 1.0: earlier versions take key names
/// ("ctrl+v"), later ones take `keycode:pressed` pairs. Debian and Ubuntu still
/// ship 0.1.8, so both spellings have to be supported.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Syntax {
    /// ydotool < 1.0 — `ydotool key ctrl+v`
    Names,
    /// ydotool >= 1.0 — `ydotool key 29:1 47:1 47:0 29:0`
    Keycodes,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Availability {
    Ready(Syntax),
    /// Binary is present but the daemon it needs is not reachable.
    DaemonNotRunning,
    NotInstalled,
}

impl Availability {
    pub fn message(self) -> Option<&'static str> {
        match self {
            Availability::Ready(_) => None,
            Availability::DaemonNotRunning => {
                Some("Copied. Start ydotoold to enable auto-paste.")
            }
            Availability::NotInstalled => Some("Copied. Install ydotool to enable auto-paste."),
        }
    }
}

async fn ydotool_version() -> Option<u32> {
    let output = Command::new("ydotool")
        .arg("--version")
        .stdin(Stdio::null())
        .output()
        .await
        .ok()?;

    // Some builds print the version to stderr rather than stdout.
    parse_major(&format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    ))
}

/// Pulls the major version out of e.g. "ydotool v1.0.4", "0.1.8-3build1".
fn parse_major(text: &str) -> Option<u32> {
    let digits: String = text
        .chars()
        .skip_while(|c| !c.is_ascii_digit())
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();

    digits.split('.').next()?.parse().ok()
}

/// The daemon owns the uinput device; without it every injection fails. Its
/// socket path is overridable, matching ydotool's own lookup order.
fn daemon_socket_present() -> bool {
    if let Ok(path) = std::env::var("YDOTOOL_SOCKET") {
        return std::path::Path::new(&path).exists();
    }
    let mut candidates = Vec::new();
    if let Ok(runtime_dir) = std::env::var("XDG_RUNTIME_DIR") {
        candidates.push(format!("{runtime_dir}/.ydotool_socket"));
    }
    candidates.push("/tmp/.ydotool_socket".to_string());
    candidates
        .iter()
        .any(|path| std::path::Path::new(path).exists())
}

pub async fn availability() -> Availability {
    let Some(major) = ydotool_version().await else {
        return Availability::NotInstalled;
    };
    if !daemon_socket_present() {
        return Availability::DaemonNotRunning;
    }
    Availability::Ready(if major >= 1 {
        Syntax::Keycodes
    } else {
        Syntax::Names
    })
}

/// Sends Ctrl+V. The caller must have put the text on the clipboard and hidden
/// the overlay first.
pub async fn paste() -> Result<(), String> {
    let syntax = match availability().await {
        Availability::Ready(syntax) => syntax,
        other => return Err(other.message().unwrap_or("auto-paste unavailable").to_string()),
    };

    tokio::time::sleep(REFOCUS_DELAY).await;

    let args: &[&str] = match syntax {
        // 29 = KEY_LEFTCTRL, 47 = KEY_V; :1 press, :0 release.
        Syntax::Keycodes => &["key", "29:1", "47:1", "47:0", "29:0"],
        Syntax::Names => &["key", "ctrl+v"],
    };

    let output = Command::new("ydotool")
        .args(args)
        .stdin(Stdio::null())
        .output()
        .await
        .map_err(|e| format!("could not run ydotool: {e}"))?;

    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    Err(format!(
        "ydotool failed: {}",
        if stderr.trim().is_empty() {
            "unknown error".to_string()
        } else {
            stderr.trim().to_string()
        }
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_upstream_version_string() {
        assert_eq!(parse_major("ydotool v1.0.4"), Some(1));
    }

    #[test]
    fn parses_debian_packaged_version_string() {
        assert_eq!(parse_major("0.1.8-3build1"), Some(0));
    }

    #[test]
    fn distinguishes_the_two_cli_syntaxes() {
        // 0.1.x takes key names, 1.x takes keycodes. Getting this backwards
        // silently produces no keypress at all.
        assert_eq!(parse_major("0.1.8").map(|m| m >= 1), Some(false));
        assert_eq!(parse_major("1.0.4").map(|m| m >= 1), Some(true));
    }

    #[test]
    fn returns_none_when_output_has_no_version() {
        assert_eq!(parse_major("command not found"), None);
    }
}
