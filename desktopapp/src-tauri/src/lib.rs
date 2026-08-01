// Learn more about Tauri commands at https://tauri.app/develop/calling-rust/

#[cfg(target_os = "linux")]
use tauri::{Manager, Emitter};
#[cfg(target_os = "linux")]
use gtk_layer_shell::{Edge, Layer, LayerShell};
#[cfg(target_os = "linux")]
use gtk::prelude::WidgetExt;
#[cfg(target_os = "linux")]
use webkit2gtk::{WebViewExt, PermissionRequestExt};
mod audio;
mod groq;
mod paste;
mod settings;

use settings::Preferences;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{AppHandle, Runtime};

static APP_VISIBLE: AtomicBool = AtomicBool::new(true);

#[tauri::command]
fn set_api_key(key: String) -> Result<(), String> {
    settings::set_api_key(&key)
}

#[tauri::command]
fn clear_api_key() -> Result<(), String> {
    settings::clear_api_key()
}

/// Reports only whether a key exists. There is deliberately no command that
/// returns the key itself, so a compromised webview cannot exfiltrate it.
#[tauri::command]
fn has_api_key() -> bool {
    settings::has_api_key()
}

#[tauri::command]
fn get_preferences<R: Runtime>(app: AppHandle<R>) -> Preferences {
    settings::load_prefs(&app)
}

#[tauri::command]
fn set_preferences<R: Runtime>(app: AppHandle<R>, prefs: Preferences) -> Result<(), String> {
    settings::save_prefs(&app, &prefs)
}

/// Puts the finished text on the clipboard and, when auto-paste is enabled,
/// drops the overlay and pastes it into whatever window had focus before.
///
/// Returns a note to show the user when the text was copied but could not be
/// pasted, so a missing ydotool degrades to "press Ctrl+V" rather than looking
/// like the app silently did nothing.
#[tauri::command]
async fn deliver_result<R: Runtime>(
    app: AppHandle<R>,
    window: tauri::WebviewWindow<R>,
    text: String,
) -> Result<Option<String>, String> {
    use tauri_plugin_clipboard_manager::ClipboardExt;

    app.clipboard()
        .write_text(text)
        .map_err(|e| format!("could not copy to clipboard: {e}"))?;

    if !settings::load_prefs(&app).auto_paste {
        return Ok(None);
    }

    match paste::availability().await {
        paste::Availability::Ready(_) => {
            // The overlay takes keyboard focus, so it has to be out of the way
            // before the keystroke is sent or it receives its own paste.
            let _ = window.hide();
            paste::paste().await.map(|()| None)
        }
        other => Ok(other.message().map(str::to_string)),
    }
}

/// Transcribes a finished recording and applies /grill or /cmd if the dictation
/// started with one. The recording is deleted afterwards either way, so audio
/// does not accumulate on disk.
#[tauri::command]
async fn process_recording<R: Runtime>(app: AppHandle<R>, path: String) -> Result<String, String> {
    let key = settings::api_key()?;
    let prefs = settings::load_prefs(&app);
    let audio_path = std::path::PathBuf::from(&path);

    let result = async {
        let transcript = groq::transcribe(&key, &audio_path, &prefs).await?;
        if transcript.is_empty() {
            return Err("Nothing was said.".to_string());
        }
        match groq::Mode::detect(&transcript) {
            Some((mode, body)) => groq::enhance(&key, &mode, &body, &prefs).await,
            None => Ok(transcript),
        }
    }
    .await;

    let _ = tokio::fs::remove_file(&audio_path).await;
    result
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(audio::commands::AudioState::new())
        .invoke_handler(tauri::generate_handler![
            set_api_key,
            clear_api_key,
            has_api_key,
            get_preferences,
            set_preferences,
            process_recording,
            deliver_result,
            audio::commands::start_recording,
            audio::commands::stop_recording
        ])
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(window) = app.get_webview_window("main") {
                let is_vis = APP_VISIBLE.load(Ordering::SeqCst);
                if is_vis {
                    APP_VISIBLE.store(false, Ordering::SeqCst);
                    window.emit("visibility-change", false).unwrap();
                } else {
                    APP_VISIBLE.store(true, Ordering::SeqCst);
                    window.show().unwrap();
                    window.set_focus().unwrap();
                    
                    let w = window.clone();
                    std::thread::spawn(move || {
                        std::thread::sleep(std::time::Duration::from_millis(50));
                        w.emit("visibility-change", true).unwrap();
                    });
                }
            }
        }))
        .setup(|app| {
            #[cfg(target_os = "linux")]
            {
                if let Some(window) = app.get_webview_window("main") {
                    if let Ok(gtk_window) = window.gtk_window() {
                        gtk_window.init_layer_shell();
                        gtk_window.set_layer(Layer::Overlay);
                        gtk_window.set_anchor(Edge::Top, true);
                        gtk_window.set_layer_shell_margin(Edge::Top, 0);
                        gtk_window.set_keyboard_interactivity(true);
                        
                        // Force specific size on Wayland
                        gtk_window.set_size_request(416, 108);
                        
                        // Handle WebKit permissions to allow microphone automatically
                        window.with_webview(|webview| {
                            webview.inner().connect_permission_request(|_, request| {
                                request.allow();
                                true
                            });
                        }).unwrap();

                        window.show().unwrap();
                    }
                }
            }
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
