//! Global shortcut registration via the XDG desktop portal.
//!
//! Wayland has no equivalent of an X11 keyboard grab, so an application cannot
//! listen for a global hotkey by itself. The compositor owns that, and the
//! portal's GlobalShortcuts interface is the sanctioned way to ask for one.
//! KDE Plasma implements it from 5.27 onwards; bound shortcuts show up in
//! System Settings under Shortcuts, where they can be rebound.
//!
//! When the portal is unavailable the app still works: the single-instance
//! handler toggles the overlay whenever the binary is launched again, so a
//! desktop-environment shortcut pointed at the binary achieves the same thing.

use ashpd::desktop::global_shortcuts::{BindShortcutsOptions, GlobalShortcuts, NewShortcut};
use ashpd::desktop::CreateSessionOptions;
use futures_util::StreamExt;

const TOGGLE_ID: &str = "toggle-overlay";
const DESCRIPTION: &str = "Show or hide the Lily overlay";
/// Only a *preferred* trigger. The compositor decides what is actually bound
/// and the user can change it, so this must not be treated as guaranteed.
const PREFERRED_TRIGGER: &str = "CTRL+ALT+SPACE";

/// Registers the shortcut and runs until the portal connection drops, invoking
/// `on_activate` each time the shortcut fires.
///
/// The returned error is informational: callers are expected to carry on
/// without a global shortcut rather than treat this as fatal.
pub async fn listen<F>(on_activate: F) -> Result<(), String>
where
    F: Fn() + Send + 'static,
{
    let shortcuts = GlobalShortcuts::new()
        .await
        .map_err(|e| format!("GlobalShortcuts portal unavailable: {e}"))?;

    let session = shortcuts
        .create_session(CreateSessionOptions::default())
        .await
        .map_err(|e| format!("could not create portal session: {e}"))?;

    // The stream has to be opened before binding, otherwise an activation that
    // arrives during the bind round-trip is lost.
    let mut activations = shortcuts
        .receive_activated()
        .await
        .map_err(|e| format!("could not subscribe to shortcut activations: {e}"))?;

    let shortcut = NewShortcut::new(TOGGLE_ID, DESCRIPTION).preferred_trigger(PREFERRED_TRIGGER);

    let bound = shortcuts
        .bind_shortcuts(&session, &[shortcut], None, BindShortcutsOptions::default())
        .await
        .map_err(|e| format!("could not bind shortcut: {e}"))?;

    // The compositor reports what it actually bound, which may differ from the
    // preferred trigger or be empty if the user has not confirmed it yet.
    match bound.response() {
        Ok(response) => {
            let triggers: Vec<String> = response
                .shortcuts()
                .iter()
                .map(|s| format!("{} = {}", s.id(), s.trigger_description()))
                .collect();
            if triggers.is_empty() {
                eprintln!("lily: portal bound no shortcut; set one in System Settings > Shortcuts");
            } else {
                eprintln!("lily: global shortcut active: {}", triggers.join(", "));
            }
        }
        Err(e) => eprintln!("lily: shortcut binding was not confirmed: {e}"),
    }

    while let Some(activation) = activations.next().await {
        if activation.shortcut_id() == TOGGLE_ID {
            on_activate();
        }
    }

    // Dropping the session tells the portal to release the binding.
    let _ = session.close().await;
    Err("portal shortcut session ended".to_string())
}
