//! Local persistence for screentime.
//!
//! Everything stays on the machine. Usage is recorded as closed intervals
//! rather than a running counter, so totals can be recomputed for any window of
//! time and a crash loses at most the interval in progress.

use rusqlite::{params, Connection};
use serde::Serialize;
use std::path::Path;
use std::sync::Mutex;

/// Intervals shorter than this are alt-tab noise rather than real usage, and
/// recording them makes the totals look busy without adding information.
const MIN_INTERVAL_SECS: i64 = 2;

pub struct Store {
    connection: Mutex<Connection>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AppTotal {
    pub app: String,
    pub seconds: i64,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self, String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let connection = Connection::open(path).map_err(|e| e.to_string())?;

        // WAL keeps the tracker's writes from blocking reads by the stats view.
        connection
            .pragma_update(None, "journal_mode", "WAL")
            .map_err(|e| e.to_string())?;

        connection
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS usage (
                     id         INTEGER PRIMARY KEY,
                     app        TEXT    NOT NULL,
                     title      TEXT    NOT NULL DEFAULT '',
                     started_at INTEGER NOT NULL,
                     ended_at   INTEGER NOT NULL
                 );
                 CREATE INDEX IF NOT EXISTS idx_usage_started ON usage(started_at);",
            )
            .map_err(|e| e.to_string())?;

        Ok(Self {
            connection: Mutex::new(connection),
        })
    }

    /// Records one completed period of focus on an application.
    pub fn record(&self, app: &str, title: &str, started_at: i64, ended_at: i64) -> Result<(), String> {
        if ended_at - started_at < MIN_INTERVAL_SECS {
            return Ok(());
        }
        self.connection
            .lock()
            .map_err(|_| "usage database lock poisoned".to_string())?
            .execute(
                "INSERT INTO usage (app, title, started_at, ended_at) VALUES (?1, ?2, ?3, ?4)",
                params![app, title, started_at, ended_at],
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// Combined seconds spent in any application matching one of `patterns`,
    /// between two timestamps.
    ///
    /// Matching is done in Rust rather than SQL because the patterns are
    /// case-insensitive substrings and pushing that into a LIKE chain would
    /// build a query from user-supplied text.
    pub fn seconds_matching(
        &self,
        patterns: &[String],
        from: i64,
        to: i64,
    ) -> Result<i64, String> {
        let wanted: Vec<String> = patterns
            .iter()
            .map(|p| p.trim().to_lowercase())
            .filter(|p| !p.is_empty())
            .collect();
        if wanted.is_empty() {
            return Ok(0);
        }

        Ok(self
            .totals_between(from, to)?
            .into_iter()
            .filter(|total| {
                let app = total.app.to_lowercase();
                wanted.iter().any(|pattern| app.contains(pattern))
            })
            .map(|total| total.seconds)
            .sum())
    }

    /// Seconds spent in matching apps for each of the last `days` days, oldest
    /// first, using local day boundaries.
    ///
    /// Queried per day rather than grouped in SQL, because the day boundary is
    /// local time including any daylight-saving shift, which SQLite's date
    /// functions would not honour.
    pub fn daily_seconds_matching(
        &self,
        patterns: &[String],
        days: i64,
        day_start: impl Fn(i64) -> i64,
        now: i64,
    ) -> Result<Vec<i64>, String> {
        let today = day_start(now);
        (0..days)
            .rev()
            .map(|offset| {
                let from = today - offset * 86_400;
                self.seconds_matching(patterns, from, from + 86_400)
            })
            .collect()
    }

    /// Total seconds per application between two timestamps, busiest first.
    ///
    /// Intervals are clamped to the requested range so an interval straddling
    /// midnight is split correctly across two days rather than counted twice.
    pub fn totals_between(&self, from: i64, to: i64) -> Result<Vec<AppTotal>, String> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| "usage database lock poisoned".to_string())?;

        let mut statement = connection
            .prepare(
                "SELECT app,
                        SUM(MIN(ended_at, ?2) - MAX(started_at, ?1)) AS seconds
                 FROM usage
                 WHERE ended_at > ?1 AND started_at < ?2
                 GROUP BY app
                 ORDER BY seconds DESC",
            )
            .map_err(|e| e.to_string())?;

        let rows = statement
            .query_map(params![from, to], |row| {
                Ok(AppTotal {
                    app: row.get(0)?,
                    seconds: row.get(1)?,
                })
            })
            .map_err(|e| e.to_string())?;

        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> Store {
        // A distinct file per test keeps them independent without needing an
        // in-memory connection, which would not exercise the real open path.
        let path = std::env::temp_dir().join(format!(
            "lily-test-{}-{:?}.db",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_file(&path);
        Store::open(&path).expect("open store")
    }

    #[test]
    fn sums_seconds_per_app() {
        let store = store();
        store.record("firefox", "docs", 100, 160).unwrap();
        store.record("firefox", "mail", 200, 240).unwrap();
        store.record("kate", "notes", 300, 330).unwrap();

        let totals = store.totals_between(0, 1_000).unwrap();
        assert_eq!(totals.len(), 2);
        assert_eq!(totals[0].app, "firefox");
        assert_eq!(totals[0].seconds, 100);
        assert_eq!(totals[1].seconds, 30);
    }

    #[test]
    fn ignores_alt_tab_length_intervals() {
        let store = store();
        store.record("firefox", "flash", 100, 101).unwrap();
        assert!(store.totals_between(0, 1_000).unwrap().is_empty());
    }

    #[test]
    fn clamps_intervals_to_the_requested_range() {
        let store = store();
        // Spans the boundary at 150; only the second half falls in range.
        store.record("firefox", "long", 100, 200).unwrap();

        let totals = store.totals_between(150, 1_000).unwrap();
        assert_eq!(totals[0].seconds, 50, "interval should be clamped, not counted whole");
    }

    #[test]
    fn excludes_intervals_outside_the_range() {
        let store = store();
        store.record("firefox", "old", 100, 200).unwrap();
        assert!(store.totals_between(500, 1_000).unwrap().is_empty());
    }
}
