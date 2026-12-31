//! What StackPort means by "start", "stop", "restart", "reload" and the two bulk verbs.
//!
//! One sequence, one place (controller ruling Q5, 2026-09-17). Every one of these is called by
//! the matching `#[tauri::command]` in [`crate::commands::services`] **and** by the menu-bar
//! item in [`crate::tray::actions`], so "what does start mean" cannot drift between the window
//! and the tray. They take `&AppState` rather than the Tauri `State<'_, T>` wrapper, which is
//! what makes them callable — and unit-testable — without a running app.
use crate::core::errors::{AppError, AppResult};
use crate::core::state::AppState;
use crate::core::text::msg;
use crate::dns::service::DNS_ID;
use crate::services::runtime::ServiceStatus;

use super::all_statuses;

pub(crate) async fn start_checked(state: &AppState, id: &str) -> AppResult<ServiceStatus> {
    if id == DNS_ID {
        return state.dns()?.start().await;
    }
    let sup = state.supervisor()?;
    sup.refresh();
    sup.start(id).await
}

pub(crate) async fn stop_checked(state: &AppState, id: &str) -> AppResult<ServiceStatus> {
    if id == DNS_ID {
        return state.dns()?.stop().await;
    }
    let sup = state.supervisor()?;
    sup.refresh();
    sup.stop(id).await
}

pub(crate) async fn restart_checked(state: &AppState, id: &str) -> AppResult<ServiceStatus> {
    if id == DNS_ID {
        return state.dns()?.restart().await;
    }
    let sup = state.supervisor()?;
    sup.refresh();
    sup.restart(id).await
}

pub(crate) async fn reload_checked(state: &AppState, id: &str) -> AppResult<ServiceStatus> {
    if id == DNS_ID {
        // Nothing to signal: the server reads the TLD list per query, so the only thing a
        // reload could mean here is a restart.
        return Err(AppError::invalid(msg!(
            "Yerleşik DNS yeniden yüklenmez; yeniden başlat",
            "The built-in DNS server has no reload; restart it instead"
        )));
    }
    let sup = state.supervisor()?;
    sup.refresh();
    sup.reload(id).await
}

/// DNS first, for the same reason as at boot: nginx's vhosts and phpMyAdmin are reached by name.
/// A per-service failure is logged and carried on its own card in the returned list, never
/// returned as the verb's error — one daemon that will not come up must not hide the rest.
pub(crate) async fn start_all_checked(state: &AppState) -> AppResult<Vec<ServiceStatus>> {
    let sup = state.supervisor()?;
    let dns = state.dns()?;
    if !dns.is_running() {
        if let Err(e) = dns.start().await {
            log::warn!("start_all: {DNS_ID}: {e}");
        }
    }
    let results = sup.start_all(false).await;
    for (id, r) in &results {
        if let Err(e) = r {
            log::warn!("start_all: {id}: {e}");
        }
    }
    all_statuses(state)
}

/// And DNS last on the way down: the daemons stopping above may still be resolving names on
/// their way out. A DNS that is already stopped is the normal case, not a failure.
pub(crate) async fn stop_all_checked(state: &AppState) -> AppResult<Vec<ServiceStatus>> {
    let sup = state.supervisor()?;
    sup.stop_all().await;
    match state.dns()?.stop().await {
        Ok(_) => {}
        Err(e) if e.kind == crate::core::errors::ErrorKind::NotRunning => {}
        Err(e) => log::warn!("stop_all: {DNS_ID}: {e}"),
    }
    all_statuses(state)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::services::tests::state_with_nginx;
    use crate::core::errors::ErrorKind;
    use crate::dns::service::DNS_ID;

    /// Ruling Q5: the tray and the IPC command run **one** sequence, and that sequence brings the
    /// DNS server up before the daemons — nginx's vhosts and phpMyAdmin are reached by name, and
    /// the names only resolve while it is up.
    #[tokio::test(flavor = "multi_thread")]
    async fn start_all_brings_the_dns_server_up_and_lists_it_first() {
        let (_tmp, state) = state_with_nginx();
        assert!(!state.dns().unwrap().is_running());

        let list = start_all_checked(&state).await.unwrap();

        assert!(
            state.dns().unwrap().is_running(),
            "the DNS server is part of the bulk start"
        );
        assert_eq!(
            list.first().map(|s| s.id.as_str()),
            Some(DNS_ID),
            "{list:?}"
        );
        let _ = state.dns().unwrap().stop().await;
    }

    /// And on the way down it is the last one: the daemons stopping above may still be resolving
    /// names on their way out. A DNS that is already down is the normal case, not a failure.
    #[tokio::test(flavor = "multi_thread")]
    async fn stop_all_takes_the_dns_server_down_and_tolerates_it_being_down_already() {
        let (_tmp, state) = state_with_nginx();
        state.dns().unwrap().start().await.unwrap();

        let list = stop_all_checked(&state).await.unwrap();

        assert!(!state.dns().unwrap().is_running());
        assert_eq!(
            list.first().map(|s| s.id.as_str()),
            Some(DNS_ID),
            "{list:?}"
        );
        // The second pass finds nothing running and still answers with the full list.
        assert!(stop_all_checked(&state).await.is_ok());
    }

    /// The tray builds its menu from a snapshot and acts on it later; a service uninstalled in
    /// between has to come back as a plain "not installed", which is what `tray::actions` turns
    /// into a log line instead of an error dialog.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_verb_for_a_service_that_is_gone_says_it_is_not_installed() {
        let (_tmp, state) = state_with_nginx();
        for result in [
            start_checked(&state, "does-not-exist").await,
            stop_checked(&state, "does-not-exist").await,
            restart_checked(&state, "does-not-exist").await,
            reload_checked(&state, "does-not-exist").await,
        ] {
            assert_eq!(result.unwrap_err().kind, ErrorKind::NotInstalled);
        }
    }
}
