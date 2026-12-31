//! Looks for a newer package list in the background, so new versions show up without anybody
//! pressing "Kataloğu yenile". It only ever refreshes the list; installing is the user's click.

use std::time::{Duration, SystemTime};

use tauri::{AppHandle, Manager};

use super::notify;
use crate::core::state::AppState;
use crate::installer::catalog;
use crate::installer::news::{ensure_baseline, news_since};
use crate::services::series::listed_series;

/// The list changes at most once a day.
pub(crate) const CHECK_EVERY: Duration = Duration::from_secs(6 * 60 * 60);
/// At login the network is often not up yet, and an unfinished setup may be finished by then.
pub(crate) const RETRY_AFTER: Duration = Duration::from_secs(15 * 60);
/// How often the clock is looked at while waiting.
const TICK: Duration = Duration::from_secs(5 * 60);

/// Starts the check that runs for as long as the app does.
pub fn install(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            let wait = match app.try_state::<AppState>() {
                Some(state) => {
                    let known = listed_series(&state.registry, &state.manifest());
                    let wait = check(&state, &catalog::manifest_url()).await;
                    notify::announce_series(&app, &news_since(&state, &known));
                    wait
                }
                None => RETRY_AFTER,
            };
            sleep_for(wait).await;
        }
    });
}

/// Waits on the clock instead of on a timer: timers stand still while the Mac sleeps, and a
/// laptop that is mostly closed would check for updates days apart.
async fn sleep_for(wait: Duration) {
    let since = SystemTime::now();
    loop {
        let left = remaining(since, wait, SystemTime::now());
        if left.is_zero() {
            return;
        }
        tokio::time::sleep(left.min(TICK)).await;
    }
}

/// How much of `wait` is left at `now` when it began at `since`; nothing if the clock went back.
fn remaining(since: SystemTime, wait: Duration, now: SystemTime) -> Duration {
    now.duration_since(since)
        .map_or(Duration::ZERO, |passed| wait.saturating_sub(passed))
}

/// One check; answers how long to wait for the next one.
///
/// Nothing is asked before setup is complete: the wizard fetches the list itself when it opens its
/// packages step and then works through what it shows.
pub(crate) async fn check(state: &AppState, url: &str) -> Duration {
    let ready = state
        .runtime()
        .is_ok_and(|rt| rt.config.get().setup.completed);
    if !ready {
        return RETRY_AFTER;
    }
    if let Err(e) = ensure_baseline(state) {
        log::warn!("new series will not be announced: {e}");
    }
    match catalog::refresh_from(state, url).await {
        // `refresh_from` logs and announces what it adopted.
        Ok(_) => CHECK_EVERY,
        // Nobody asked for this check, so nobody is interrupted because it failed.
        Err(e) => {
            log::info!(
                "background catalog check failed: {} {:?}",
                e.message,
                e.details
            );
            RETRY_AFTER
        }
    }
}

#[cfg(test)]
#[path = "updates_tests.rs"]
mod tests;
