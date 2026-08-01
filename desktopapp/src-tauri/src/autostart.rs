//! Starting Lily with the desktop session.
//!
//! Screentime tracking is only meaningful if it runs whenever the user is at
//! the machine, so the app needs to come up at login rather than being
//! launched by hand.
//!
//! Implemented by writing a desktop entry into the XDG autostart directory,
//! which every major Linux desktop honours, rather than by depending on a
//! plugin or a systemd user unit.

use std::path::PathBuf;

const ENTRY_NAME: &str = "lily.desktop";
/// Passed by the autostart entry so a login does not put the overlay on screen
/// in front of whatever the user is doing.
pub const HIDDEN_FLAG: &str = "--hidden";

fn autostart_dir() -> Result<PathBuf, String> {
    let base = std::env::var("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|_| {
            std::env::var("HOME")
                .map(|home| PathBuf::from(home).join(".config"))
                .map_err(|e| e.to_string())
        })?;
    Ok(base.join("autostart"))
}

fn entry_path() -> Result<PathBuf, String> {
    Ok(autostart_dir()?.join(ENTRY_NAME))
}

pub fn is_enabled() -> bool {
    entry_path().map(|path| path.exists()).unwrap_or(false)
}

pub fn set_enabled(enabled: bool) -> Result<(), String> {
    let path = entry_path()?;
    if !enabled {
        return match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!("could not remove autostart entry: {e}")),
        };
    }

    let exe = std::env::current_exe()
        .map_err(|e| format!("could not locate the Lily binary: {e}"))?;

    std::fs::create_dir_all(autostart_dir()?)
        .map_err(|e| format!("could not create the autostart directory: {e}"))?;

    // X-GNOME-Autostart-enabled is honoured by GNOME; the others are the
    // portable keys. Terminal=false keeps a console from flashing at login.
    let entry = format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=Lily\n\
         Comment=Voice overlay and screentime tracking\n\
         Exec={} {}\n\
         Icon=com.stealthtensor.lily\n\
         Terminal=false\n\
         Categories=Utility;\n\
         X-GNOME-Autostart-enabled=true\n",
        exe.display(),
        HIDDEN_FLAG
    );

    std::fs::write(&path, entry).map_err(|e| format!("could not write autostart entry: {e}"))
}

/// Whether this process was started by the autostart entry, and so should come
/// up without showing the overlay.
pub fn started_hidden() -> bool {
    std::env::args().any(|arg| arg == HIDDEN_FLAG)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entry_lands_in_the_xdg_autostart_directory() {
        let dir = std::env::temp_dir().join(format!("lily-autostart-{}", std::process::id()));
        // Safe here: the test is single-threaded with respect to this variable
        // and restores nothing, since each run uses a unique directory.
        std::env::set_var("XDG_CONFIG_HOME", &dir);

        assert!(!is_enabled(), "should start out disabled");

        set_enabled(true).expect("enable");
        assert!(is_enabled(), "entry should exist after enabling");

        let written = std::fs::read_to_string(dir.join("autostart").join(ENTRY_NAME)).unwrap();
        assert!(written.contains("[Desktop Entry]"));
        assert!(
            written.contains(HIDDEN_FLAG),
            "autostart must not put the overlay on screen at login"
        );

        set_enabled(false).expect("disable");
        assert!(!is_enabled());

        // Disabling twice must not error.
        set_enabled(false).expect("second disable should be a no-op");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
