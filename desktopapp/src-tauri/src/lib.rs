// Learn more about Tauri commands at https://tauri.app/develop/calling-rust/

use tauri::Emitter;
#[cfg(target_os = "linux")]
use gtk_layer_shell::{Edge, Layer, LayerShell};
#[cfg(target_os = "linux")]
use gtk::prelude::WidgetExt;
#[cfg(target_os = "linux")]
use webkit2gtk::{WebViewExt, PermissionRequestExt};
mod audio;
#[cfg(target_os = "linux")]
mod autostart;
mod focus;
mod groq;
mod paste;
mod settings;
mod shell;
#[cfg(target_os = "linux")]
mod shortcut;
mod store;
#[cfg(target_os = "linux")]
mod vision;
#[cfg(target_os = "linux")]
mod tracker;

use settings::Preferences;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{AppHandle, Runtime};

static APP_VISIBLE: AtomicBool = AtomicBool::new(true);

/// Delay before telling the frontend it is visible, so the window is mapped
/// before the CSS transition starts and the overlay does not flicker.
const SHOW_TRANSITION_DELAY: std::time::Duration = std::time::Duration::from_millis(50);

/// Forces the overlay on screen regardless of current state.
///
/// Used by focus warnings, which must interrupt rather than toggle: a warning
/// that hid the overlay because it happened to be visible would be useless.
fn show_overlay<R: Runtime>(app: &AppHandle<R>) {
    use tauri::Manager;

    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    APP_VISIBLE.store(true, Ordering::SeqCst);
    if window.show().is_err() {
        return;
    }
    let _ = window.set_focus();

    let w = window.clone();
    std::thread::spawn(move || {
        std::thread::sleep(SHOW_TRANSITION_DELAY);
        let _ = w.emit("visibility-change", true);
    });
}

/// Shows the overlay if hidden, hides it if shown.
///
/// Reached from two places: the portal global shortcut, and the single-instance
/// handler when the binary is launched again. Both need identical behaviour.
fn toggle_overlay<R: Runtime>(app: &AppHandle<R>) {
    use tauri::Manager;

    let Some(window) = app.get_webview_window("main") else {
        return;
    };

    if APP_VISIBLE.load(Ordering::SeqCst) {
        APP_VISIBLE.store(false, Ordering::SeqCst);
        // The frontend runs the fade-out and then makes the window
        // click-through; it is not hidden outright here.
        let _ = window.emit("visibility-change", false);
        return;
    }

    APP_VISIBLE.store(true, Ordering::SeqCst);
    if window.show().is_err() {
        return;
    }
    let _ = window.set_focus();

    let w = window.clone();
    std::thread::spawn(move || {
        std::thread::sleep(SHOW_TRANSITION_DELAY);
        let _ = w.emit("visibility-change", true);
    });
}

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

#[tauri::command]
fn get_autostart() -> bool {
    #[cfg(target_os = "linux")]
    {
        autostart::is_enabled()
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

#[tauri::command]
fn set_autostart(_enabled: bool) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        autostart::set_enabled(_enabled)
    }
    #[cfg(not(target_os = "linux"))]
    {
        Err("autostart is only implemented on Linux".to_string())
    }
}

/// Screentime per application over the last `hours` hours, busiest first.
#[tauri::command]
fn usage_totals<R: Runtime>(
    app: AppHandle<R>,
    hours: i64,
) -> Result<Vec<store::AppTotal>, String> {
    use tauri::Manager;

    let now = chrono::Local::now().timestamp();
    let from = now - hours.max(1) * 3600;
    app.state::<std::sync::Arc<store::Store>>()
        .totals_between(from, now)
}

/// How the user has done against their daily budget over the last week.
#[tauri::command]
fn focus_score<R: Runtime>(app: AppHandle<R>) -> Result<focus::Score, String> {
    use chrono::{Local, TimeZone};
    use tauri::Manager;

    let prefs = settings::load_prefs(&app);
    let now = Local::now().timestamp();

    let day_start = |at: i64| -> i64 {
        Local
            .timestamp_opt(at, 0)
            .single()
            .and_then(|dt| {
                Local
                    .from_local_datetime(&dt.date_naive().and_hms_opt(0, 0, 0)?)
                    .earliest()
            })
            .map(|dt| dt.timestamp())
            .unwrap_or(at - at.rem_euclid(86_400))
    };

    let daily = app.state::<std::sync::Arc<store::Store>>().daily_seconds_matching(
        &prefs.focus.distraction_apps,
        7,
        day_start,
        now,
    )?;

    Ok(focus::score(&daily, prefs.focus.daily_limit_minutes))
}

/// Reviews the last week of usage.
///
/// Only application names and durations are sent. Window titles never leave the
/// machine.
#[tauri::command]
async fn weekly_review<R: Runtime>(app: AppHandle<R>) -> Result<groq::Review, String> {
    use tauri::Manager;

    let key = settings::api_key_async().await?;
    let prefs = settings::load_prefs(&app);

    let now = chrono::Local::now().timestamp();
    let totals = app
        .state::<std::sync::Arc<store::Store>>()
        .totals_between(now - 7 * 86_400, now)?
        .into_iter()
        .map(|total| (total.app, total.seconds))
        .collect::<Vec<_>>();

    let digest = groq::usage_digest(&totals);
    groq::weekly_review(&key, &digest, prefs.focus.daily_limit_minutes, &prefs).await
}

/// The outcome of a dictation.
///
/// `needs_approval` marks a proposed shell command, which the overlay must show
/// for confirmation instead of pasting.
#[derive(serde::Serialize)]
pub struct Dictation {
    text: String,
    needs_approval: bool,
    /// Set when /grill wants an answer before it will write anything.
    question: Option<String>,
    /// The original thought, carried back so the follow-up keeps its context.
    seed: Option<String>,
}

/// Transcribes a finished recording and applies /grill, /cmd or /run if the
/// dictation started with one. The recording is deleted afterwards either way,
/// so audio does not accumulate on disk.
#[tauri::command]
async fn process_recording<R: Runtime>(
    app: AppHandle<R>,
    path: String,
) -> Result<Dictation, String> {
    // Stage markers. A hang here is otherwise invisible: the UI just sits on
    // "Transcribing" with no way to tell which step never returned.
    eprintln!("lily: reading key");
    let key = settings::api_key_async().await?;
    let prefs = settings::load_prefs(&app);
    let audio_path = std::path::PathBuf::from(&path);

    let result = async {
        eprintln!("lily: transcribing {}", audio_path.display());
        let transcript = groq::transcribe(&key, &audio_path, &prefs).await?;
        eprintln!("lily: transcript = {transcript:?}");
        if transcript.is_empty() {
            return Err("Nothing was said.".to_string());
        }

        let Some((mode, body)) = groq::Mode::detect(&transcript) else {
            return Ok(Dictation {
                text: transcript,
                needs_approval: false,
                question: None,
                seed: None,
            });
        };

        // /see needs a picture of the screen, which only the portal can give
        // us, and only with the user's approval each time.
        #[cfg(target_os = "linux")]
        if mode == groq::Mode::See {
            eprintln!("lily: requesting screen capture");
            let image = vision::capture_as_data_url().await?;
            let answer = groq::see(&key, &body, &image).await?;
            return Ok(Dictation {
                text: answer,
                needs_approval: false,
                question: None,
                seed: None,
            });
        }

        // /grill is a conversation, not a single rewrite: it comes back with a
        // question for the user rather than finished text.
        if mode == groq::Mode::Grill {
            let step = groq::grill(&key, &body, &[], &prefs).await?;
            return Ok(Dictation {
                text: step.text.clone().unwrap_or_default(),
                needs_approval: false,
                question: step.question,
                seed: Some(body),
            });
        }

        let output = groq::enhance(&key, &mode, &body, &prefs).await?;
        if !mode.is_proposal() {
            return Ok(Dictation {
                text: output,
                needs_approval: false,
                question: None,
                seed: None,
            });
        }

        match shell::clean_proposal(&output) {
            Some(command) => Ok(Dictation {
                text: command,
                needs_approval: true,
                question: None,
                seed: None,
            }),
            None => Err("No command for that.".to_string()),
        }
    }
    .await;

    let _ = tokio::fs::remove_file(&audio_path).await;
    result
}

/// Continues a /grill session with the user's answer to the last question.
#[tauri::command]
async fn grill_answer<R: Runtime>(
    app: AppHandle<R>,
    seed: String,
    history: Vec<groq::Turn>,
) -> Result<Dictation, String> {
    let key = settings::api_key_async().await?;
    let prefs = settings::load_prefs(&app);
    let step = groq::grill(&key, &seed, &history, &prefs).await?;
    Ok(Dictation {
        text: step.text.clone().unwrap_or_default(),
        needs_approval: false,
        question: step.question,
        seed: Some(seed),
    })
}

/// Runs a command the user approved in the overlay.
///
/// Reached only from the confirmation control. There is deliberately no path
/// from a transcription straight to execution: a misheard word is a different
/// command, so approval is always a separate, explicit act.
#[tauri::command]
async fn run_command(command: String) -> Result<String, String> {
    shell::run(&command).await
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
            usage_totals,
            get_autostart,
            set_autostart,
            run_command,
            weekly_review,
            grill_answer,
            focus_score,
            audio::commands::start_recording,
            audio::commands::stop_recording
        ])
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            toggle_overlay(app);
        }))
        .setup(|app| {
            use tauri::Manager;

            let db_path = app
                .path()
                .app_data_dir()
                .map_err(|e| format!("no app data dir: {e}"))?
                .join("usage.db");
            let usage_store = std::sync::Arc::new(store::Store::open(&db_path)?);
            app.manage(usage_store.clone());

            #[cfg(target_os = "linux")]
            {
                // Tracking is a background concern: if KWin scripting is
                // unavailable the rest of the app must still work.
                let settings_handle = app.handle().clone();
                let warning_handle = app.handle().clone();
                let tracker = std::sync::Arc::new(tracker::Tracker::new(usage_store).with_focus(
                    tracker::FocusHooks {
                        // Read per check rather than cached, so edits to the
                        // settings take effect without a restart.
                        settings: Box::new(move || settings::load_prefs(&settings_handle).focus),
                        on_warning: Box::new(move |warning| {
                            let _ = warning_handle.emit("focus-warning", warning);
                            let app = warning_handle.clone();
                            let on_main = app.clone();
                            let _ = app.run_on_main_thread(move || show_overlay(&on_main));
                        }),
                    },
                ));
                let handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    match tracker::start(tracker.clone()).await {
                        Ok(connection) => {
                            // Both the connection and the tracker have to stay
                            // alive for the process lifetime, so they are parked
                            // in managed state rather than dropped here.
                            handle.manage(connection);
                            handle.manage(tracker);
                        }
                        Err(err) => eprintln!("lily: screentime tracking disabled ({err})"),
                    }
                });
            }

            #[cfg(target_os = "linux")]
            {
                // Tauri does not raise RunEvent::Exit for SIGTERM or SIGINT, so
                // without this a `kill` or a Ctrl-C leaves the KWin script
                // loaded and loses the interval in progress.
                let handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    use tokio::signal::unix::{signal, SignalKind};

                    let (Ok(mut term), Ok(mut int)) = (
                        signal(SignalKind::terminate()),
                        signal(SignalKind::interrupt()),
                    ) else {
                        return;
                    };
                    tokio::select! {
                        _ = term.recv() => {}
                        _ = int.recv() => {}
                    }
                    shutdown(&handle);
                    std::process::exit(0);
                });
            }

            #[cfg(target_os = "linux")]
            {
                // Ask the compositor for a real global shortcut. If the portal
                // is missing or refuses, the app carries on without one and the
                // single-instance relaunch path still toggles the overlay.
                let handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    let for_callback = handle.clone();
                    let result = shortcut::listen(move || {
                        // Window operations must not run on the portal's task.
                        let app = for_callback.clone();
                        let on_main = app.clone();
                        let _ = app.run_on_main_thread(move || toggle_overlay(&on_main));
                    })
                    .await;

                    if let Err(err) = result {
                        eprintln!(
                            "lily: global shortcut unavailable ({err}). \
                             Bind a shortcut to the lily binary instead."
                        );
                    }
                });
            }
            #[cfg(target_os = "linux")]
            {
                if let Some(window) = app.get_webview_window("main") {
                    if let Ok(gtk_window) = window.gtk_window() {
                        if std::env::var("LILY_NO_LAYER_SHELL").is_ok() {
                            // Escape hatch for debugging: layer-shell surfaces
                            // are invisible to some screen-capture paths, which
                            // makes the overlay impossible to inspect.
                            let _ = window.show();
                            return Ok(());
                        }
                        gtk_window.init_layer_shell();
                        gtk_window.set_layer(Layer::Overlay);
                        gtk_window.set_anchor(Edge::Top, true);
                        gtk_window.set_layer_shell_margin(Edge::Top, 0);
                        gtk_window.set_keyboard_interactivity(true);
                        
                        // Force specific size on Wayland
                        gtk_window.set_size_request(680, 260);
                        
                        // Handle WebKit permissions to allow microphone automatically
                        window.with_webview(|webview| {
                            webview.inner().connect_permission_request(|_, request| {
                                request.allow();
                                true
                            });
                        }).unwrap();

                        // At login the app comes up to track in the background;
                        // putting the overlay in front of whatever the user is
                        // doing would make autostart intolerable.
                        if autostart::started_hidden() {
                            APP_VISIBLE.store(false, Ordering::SeqCst);
                            let _ = window.hide();
                        } else {
                            let _ = window.show();
                        }
                    }
                }
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|_handle, event| {
            if matches!(event, tauri::RunEvent::Exit) {
                shutdown(_handle);
            }
        });
}

/// Releases everything that outlives the process if left alone.
///
/// Runs from two paths, a normal quit and a signal, and must therefore be safe
/// to call more than once.
#[cfg(target_os = "linux")]
fn shutdown<R: Runtime>(handle: &AppHandle<R>) {
    use tauri::Manager;

    // Write out the interval in progress, otherwise the last stretch of usage
    // before quitting is lost.
    if let Some(tracker) = handle.try_state::<std::sync::Arc<tracker::Tracker>>() {
        tracker.flush();
    }
    // Remove the script from KWin. Left behind, it keeps calling a D-Bus name
    // that no longer exists on every focus change until the session ends.
    tracker::stop_blocking();
}

#[cfg(not(target_os = "linux"))]
fn shutdown<R: Runtime>(_handle: &AppHandle<R>) {}
