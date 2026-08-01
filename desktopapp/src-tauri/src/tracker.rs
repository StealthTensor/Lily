//! Screentime tracking on KDE Plasma Wayland.
//!
//! A Wayland client cannot ask which window has focus, so this runs a small
//! script inside KWin itself (see assets/kwin-tracker.js). The script watches
//! focus changes and calls back into the D-Bus service defined here, which
//! turns the stream of focus events into closed usage intervals.
//!
//! Time while the session is locked is discarded: leaving a video paused on
//! screen overnight should not read as eight hours of usage.

use crate::focus::{self, FocusSettings, Warning};
use crate::store::Store;
use std::sync::{Arc, Mutex};
use zbus::{connection, interface};

/// Supplies the current focus settings and receives warnings.
///
/// Kept as callbacks so the tracker does not depend on Tauri, which is what
/// lets its logic be exercised in tests.
pub struct FocusHooks {
    pub settings: Box<dyn Fn() -> FocusSettings + Send + Sync>,
    pub on_warning: Box<dyn Fn(Warning) + Send + Sync>,
}

const KWIN_SERVICE: &str = "org.kde.KWin";
const KWIN_SCRIPTING_PATH: &str = "/Scripting";
const KWIN_SCRIPTING_IFACE: &str = "org.kde.kwin.Scripting";
const SCRIPT_NAME: &str = "lily-tracker";

pub const DBUS_SERVICE: &str = "com.stealthtensor.Lily";
pub const DBUS_PATH: &str = "/Tracker";

const SCRIPT_SOURCE: &str = include_str!("../assets/kwin-tracker.js");

fn now() -> i64 {
    chrono::Local::now().timestamp()
}

/// Local midnight, so the daily budget resets when the user's day does rather
/// than at UTC midnight.
fn start_of_today() -> i64 {
    use chrono::{Local, TimeZone};

    let today = Local::now().date_naive();
    Local
        .from_local_datetime(&today.and_hms_opt(0, 0, 0).expect("midnight is a valid time"))
        .earliest()
        .map(|dt| dt.timestamp())
        // A daylight-saving jump can leave local midnight nonexistent; falling
        // back to 24 hours keeps the budget working rather than panicking.
        .unwrap_or_else(|| now() - 86_400)
}

/// The interval currently being accumulated.
struct Current {
    app: String,
    title: String,
    started_at: i64,
}

pub struct Tracker {
    store: Arc<Store>,
    current: Mutex<Option<Current>>,
    focus: Option<FocusHooks>,
    last_warned_at: Mutex<Option<i64>>,
}

impl Tracker {
    pub fn new(store: Arc<Store>) -> Self {
        Self {
            store,
            current: Mutex::new(None),
            focus: None,
            last_warned_at: Mutex::new(None),
        }
    }

    pub fn with_focus(mut self, hooks: FocusHooks) -> Self {
        self.focus = Some(hooks);
        self
    }

    /// Checks the new application against the focus budget and, if it is over,
    /// hands a warning to the hook.
    ///
    /// Deliberately runs after the previous interval has been written, so the
    /// time just spent counts towards the total being tested.
    fn check_focus(&self, app: &str, now: i64) {
        let Some(hooks) = &self.focus else {
            return;
        };
        let settings = (hooks.settings)();
        if !settings.enabled || !settings.is_distraction(app) {
            return;
        }

        let start_of_day = start_of_today();
        let used = match self
            .store
            .seconds_matching(&settings.distraction_apps, start_of_day, now)
        {
            Ok(used) => used,
            Err(err) => {
                eprintln!("lily: could not total distraction time: {err}");
                return;
            }
        };

        let Ok(mut last) = self.last_warned_at.lock() else {
            return;
        };
        if let Some(warning) = focus::evaluate(&settings, app, used, now, *last) {
            *last = Some(now);
            (hooks.on_warning)(warning);
        }
    }

    /// Closes the interval in progress and starts a new one. An empty `app`
    /// closes the current interval without opening another, which is what the
    /// script sends when focus leaves every window or the session locks.
    pub fn switch_to(&self, app: &str, title: &str) {
        let at = now();
        let Ok(mut current) = self.current.lock() else {
            return;
        };

        if let Some(previous) = current.take() {
            // A failed write must not stop tracking; the next interval should
            // still be recorded.
            if let Err(err) = self
                .store
                .record(&previous.app, &previous.title, previous.started_at, at)
            {
                eprintln!("lily: could not record usage: {err}");
            }
        }

        if app.is_empty() {
            return;
        }

        *current = Some(Current {
            app: app.to_string(),
            title: title.to_string(),
            started_at: at,
        });
        // Released before the focus check, which reads the database and may
        // call back into the UI.
        drop(current);

        self.check_focus(app, at);
    }

    /// Writes out the interval in progress, for shutdown.
    pub fn flush(&self) {
        self.switch_to("", "");
    }
}

/// D-Bus surface the KWin script calls into.
struct TrackerService {
    tracker: Arc<Tracker>,
}

#[interface(name = "com.stealthtensor.Lily.Tracker")]
impl TrackerService {
    fn active_window_changed(&self, app: String, title: String) {
        self.tracker.switch_to(&app, &title);
    }
}

/// Publishes the D-Bus service and injects the script into KWin.
///
/// Returns the connection, which must be held for as long as tracking should
/// continue: dropping it removes the service and the script's calls start
/// failing.
pub async fn start(tracker: Arc<Tracker>) -> Result<zbus::Connection, String> {
    let connection = connection::Builder::session()
        .map_err(|e| format!("no session bus: {e}"))?
        .name(DBUS_SERVICE)
        .map_err(|e| format!("could not claim {DBUS_SERVICE}: {e}"))?
        .serve_at(DBUS_PATH, TrackerService { tracker })
        .map_err(|e| format!("could not serve {DBUS_PATH}: {e}"))?
        .build()
        .await
        .map_err(|e| format!("could not start D-Bus service: {e}"))?;

    install_kwin_script(&connection).await?;
    Ok(connection)
}

/// KWin's loadScript takes a path, not source, so the script is written out
/// next to the app's data first. Reloading over a previous copy is why the old
/// one is unloaded before loading again -- otherwise a restart leaves two
/// copies running and every interval is recorded twice.
async fn install_kwin_script(connection: &zbus::Connection) -> Result<(), String> {
    let script_path = std::env::temp_dir().join("lily-kwin-tracker.js");
    std::fs::write(&script_path, SCRIPT_SOURCE)
        .map_err(|e| format!("could not write KWin script: {e}"))?;

    let proxy = zbus::Proxy::new(
        connection,
        KWIN_SERVICE,
        KWIN_SCRIPTING_PATH,
        KWIN_SCRIPTING_IFACE,
    )
    .await
    .map_err(|e| format!("KWin scripting unavailable: {e}"))?;

    let _: Result<bool, _> = proxy.call("unloadScript", &(SCRIPT_NAME)).await;

    let path = script_path.to_string_lossy().to_string();
    let _: i32 = proxy
        .call("loadScript", &(path.as_str(), SCRIPT_NAME))
        .await
        .map_err(|e| format!("could not load KWin script: {e}"))?;

    proxy
        .call::<_, _, ()>("start", &())
        .await
        .map_err(|e| format!("could not start KWin script: {e}"))?;

    Ok(())
}

/// Removes the script from KWin. Without this the script keeps running after
/// Lily exits and calls into a D-Bus name that no longer exists on every focus
/// change, logging an error each time until the session ends.
///
/// This deliberately opens its own blocking connection rather than reusing the
/// tracker's. It runs during shutdown, by which point the async executor
/// driving that connection is no longer being polled, so an await on it never
/// completes and the unload is silently skipped.
pub fn stop_blocking() {
    // zbus::blocking drives its own runtime internally, which panics if the
    // calling thread is already driving one. Shutdown reaches this from a tokio
    // worker via the signal handler, so the work is handed to a plain thread.
    let _ = std::thread::spawn(|| {
        let Ok(connection) = zbus::blocking::Connection::session() else {
            return;
        };
        let Ok(proxy) = zbus::blocking::Proxy::new(
            &connection,
            KWIN_SERVICE,
            KWIN_SCRIPTING_PATH,
            KWIN_SCRIPTING_IFACE,
        ) else {
            return;
        };
        if let Err(err) = proxy.call::<_, _, bool>("unloadScript", &(SCRIPT_NAME)) {
            eprintln!("lily: could not unload KWin script: {err}");
        }
    })
    .join();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tracker() -> (Arc<Tracker>, Arc<Store>) {
        let path = std::env::temp_dir().join(format!(
            "lily-tracker-test-{}-{:?}.db",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_file(&path);
        let store = Arc::new(Store::open(&path).expect("open store"));
        (Arc::new(Tracker::new(store.clone())), store)
    }

    #[test]
    fn does_not_record_until_an_interval_closes() {
        let (tracker, store) = tracker();
        tracker.switch_to("firefox", "docs");
        assert!(
            store.totals_between(0, i64::MAX).unwrap().is_empty(),
            "an open interval should not be recorded yet"
        );
    }

    #[test]
    fn warns_when_a_distraction_passes_the_daily_budget() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let path = std::env::temp_dir().join(format!("lily-focus-test-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let store = Arc::new(Store::open(&path).expect("open store"));

        // A short stretch of use, inside today whatever the hour, against a
        // zero-minute budget.
        //
        // The budget resets at local midnight, so a test that banked two hours
        // "earlier today" against a one-hour limit passed during the day and
        // failed just after midnight, when almost none of that window still
        // counted as today. A zero limit makes the assertion independent of the
        // wall clock; the size of the daily total is covered by the focus
        // module's own tests.
        let now = now();
        store
            .record("youtube-music", "album", now - 5, now - 1)
            .unwrap();

        let warnings = Arc::new(AtomicUsize::new(0));
        let counter = warnings.clone();
        let tracker = Tracker::new(store).with_focus(FocusHooks {
            settings: Box::new(|| FocusSettings {
                enabled: true,
                distraction_apps: vec!["youtube".into()],
                daily_limit_minutes: 0,
            }),
            on_warning: Box::new(move |_| {
                counter.fetch_add(1, Ordering::SeqCst);
            }),
        });

        tracker.switch_to("youtube-music", "album");
        assert_eq!(warnings.load(Ordering::SeqCst), 1);

        // A second switch inside the cooldown must stay silent.
        tracker.switch_to("konsole", "shell");
        tracker.switch_to("youtube-music", "album");
        assert_eq!(warnings.load(Ordering::SeqCst), 1, "cooldown should suppress the repeat");
    }

    #[test]
    fn empty_app_closes_the_interval_without_opening_another() {
        let (tracker, _store) = tracker();
        tracker.switch_to("firefox", "docs");
        tracker.switch_to("", "");
        // A second close must be a no-op rather than recording a second row.
        tracker.switch_to("", "");
        assert!(tracker.current.lock().unwrap().is_none());
    }
}
