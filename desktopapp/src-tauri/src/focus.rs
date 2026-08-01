//! Focus enforcement.
//!
//! The decision of whether to interrupt the user is kept as a pure function so
//! it can be tested without a compositor, a database or a clock.

use serde::{Deserialize, Serialize};

/// Minimum gap between warnings. Without this, every window switch while over
/// the limit would fire another popup, which trains the user to ignore them.
const WARNING_COOLDOWN_SECS: i64 = 300;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct FocusSettings {
    pub enabled: bool,
    /// Matched case-insensitively as a substring of the window's resource
    /// class, so "youtube" catches both "YouTube Music" and a browser profile
    /// whose class embeds the site name.
    pub distraction_apps: Vec<String>,
    /// Combined daily budget across every distraction app.
    pub daily_limit_minutes: u32,
}

impl Default for FocusSettings {
    fn default() -> Self {
        Self {
            // Off until the user opts in. Nagging by default is the fastest way
            // to get an app uninstalled.
            enabled: false,
            distraction_apps: Vec::new(),
            daily_limit_minutes: 60,
        }
    }
}

impl FocusSettings {
    pub fn is_distraction(&self, app: &str) -> bool {
        if app.is_empty() {
            return false;
        }
        let app = app.to_lowercase();
        self.distraction_apps
            .iter()
            .filter(|pattern| !pattern.trim().is_empty())
            .any(|pattern| app.contains(&pattern.trim().to_lowercase()))
    }
}

/// Why the user is being interrupted, ready to show in the overlay.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Warning {
    pub app: String,
    pub used_minutes: i64,
    pub limit_minutes: i64,
    pub message: String,
}

/// How the user has done against their budget lately.
///
/// Derived from the recorded usage every time it is asked for, rather than
/// kept as a running total. A stored score can drift out of step with the data
/// it claims to describe, and can be lost or corrupted; a derived one cannot.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Score {
    pub days_under: u32,
    pub days_over: u32,
    /// Consecutive days under the limit, counting back from today.
    pub streak: u32,
    pub points: i32,
}

/// Points for a day under the budget, and the penalty for going over.
/// Staying under is worth more than slipping costs, so a single bad day does
/// not wipe out a good week and make the whole thing feel pointless.
const POINTS_PER_GOOD_DAY: i32 = 10;
const PENALTY_PER_BAD_DAY: i32 = 4;

/// Scores a run of daily totals, oldest first.
pub fn score(daily_seconds: &[i64], limit_minutes: u32) -> Score {
    let limit_secs = i64::from(limit_minutes) * 60;
    let mut days_under = 0;
    let mut days_over = 0;

    for seconds in daily_seconds {
        if *seconds <= limit_secs {
            days_under += 1;
        } else {
            days_over += 1;
        }
    }

    // Counts back from the most recent day. Today counts towards the streak
    // until it is actually broken, so the number does not read as zero all
    // morning before any usage has accumulated.
    let streak = daily_seconds
        .iter()
        .rev()
        .take_while(|seconds| **seconds <= limit_secs)
        .count() as u32;

    Score {
        days_under,
        days_over,
        streak,
        points: days_under as i32 * POINTS_PER_GOOD_DAY - days_over as i32 * PENALTY_PER_BAD_DAY,
    }
}

/// Decides whether opening `app` right now warrants a warning.
///
/// `used_today_secs` is the combined time already spent in distraction apps
/// today. `last_warned_at` is `None` if no warning has been shown yet.
pub fn evaluate(
    settings: &FocusSettings,
    app: &str,
    used_today_secs: i64,
    now: i64,
    last_warned_at: Option<i64>,
) -> Option<Warning> {
    if !settings.enabled || !settings.is_distraction(app) {
        return None;
    }

    let limit_secs = i64::from(settings.daily_limit_minutes) * 60;
    if used_today_secs < limit_secs {
        return None;
    }

    if let Some(last) = last_warned_at {
        if now - last < WARNING_COOLDOWN_SECS {
            return None;
        }
    }

    let used_minutes = used_today_secs / 60;
    let limit_minutes = i64::from(settings.daily_limit_minutes);
    Some(Warning {
        app: app.to_string(),
        used_minutes,
        limit_minutes,
        message: format!("{used_minutes} min today, limit is {limit_minutes}. Close it."),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> FocusSettings {
        FocusSettings {
            enabled: true,
            distraction_apps: vec!["youtube".into(), "reddit".into()],
            daily_limit_minutes: 60,
        }
    }

    #[test]
    fn scores_days_under_and_over_the_limit() {
        // 30, 90, 20 minutes against a 60 minute budget.
        let scored = score(&[1800, 5400, 1200], 60);
        assert_eq!(scored.days_under, 2);
        assert_eq!(scored.days_over, 1);
        assert_eq!(scored.points, 2 * 10 - 4);
    }

    #[test]
    fn streak_counts_back_from_the_most_recent_day() {
        // Bad day first, then two good ones.
        assert_eq!(score(&[9999, 60, 60], 60).streak, 2);
    }

    #[test]
    fn streak_is_zero_when_today_is_already_over() {
        assert_eq!(score(&[60, 60, 9999], 60).streak, 0);
    }

    #[test]
    fn a_day_exactly_on_the_limit_counts_as_under() {
        assert_eq!(score(&[3600], 60).days_over, 0);
    }

    #[test]
    fn scores_an_empty_history_as_neutral() {
        let scored = score(&[], 60);
        assert_eq!(scored.points, 0);
        assert_eq!(scored.streak, 0);
    }

    #[test]
    fn warns_once_the_limit_is_passed() {
        let warning = evaluate(&settings(), "YouTube Music", 3700, 10_000, None).unwrap();
        assert_eq!(warning.used_minutes, 61);
        assert_eq!(warning.limit_minutes, 60);
    }

    #[test]
    fn stays_quiet_below_the_limit() {
        assert!(evaluate(&settings(), "YouTube Music", 3500, 10_000, None).is_none());
    }

    #[test]
    fn ignores_apps_that_are_not_distractions() {
        assert!(evaluate(&settings(), "kate", 99_999, 10_000, None).is_none());
    }

    #[test]
    fn stays_quiet_while_disabled() {
        let mut settings = settings();
        settings.enabled = false;
        assert!(evaluate(&settings, "YouTube Music", 99_999, 10_000, None).is_none());
    }

    #[test]
    fn does_not_repeat_within_the_cooldown() {
        let last = Some(10_000 - WARNING_COOLDOWN_SECS + 1);
        assert!(evaluate(&settings(), "YouTube Music", 99_999, 10_000, last).is_none());
    }

    #[test]
    fn warns_again_after_the_cooldown() {
        let last = Some(10_000 - WARNING_COOLDOWN_SECS);
        assert!(evaluate(&settings(), "YouTube Music", 99_999, 10_000, last).is_some());
    }

    #[test]
    fn matches_case_insensitively_as_a_substring() {
        let settings = settings();
        assert!(settings.is_distraction("org.mpris.YOUTUBE.instance1"));
        assert!(!settings.is_distraction("konsole"));
    }

    #[test]
    fn ignores_blank_patterns_so_they_do_not_match_everything() {
        let settings = FocusSettings {
            enabled: true,
            distraction_apps: vec!["".into(), "   ".into()],
            daily_limit_minutes: 0,
        };
        assert!(!settings.is_distraction("kate"));
    }
}
