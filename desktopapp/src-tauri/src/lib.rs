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

use std::sync::atomic::{AtomicBool, Ordering};

static APP_VISIBLE: AtomicBool = AtomicBool::new(true);

#[tauri::command]
fn read_audio_file(path: String) -> Result<Vec<u8>, String> {
    std::fs::read(&path).map_err(|e| e.to_string())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(audio::commands::AudioState::new())
        .invoke_handler(tauri::generate_handler![
            read_audio_file,
            audio::commands::start_recording,
            audio::commands::stop_recording
        ])
        .plugin(tauri_plugin_fs::init())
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
