//! The two save paths (`mysql_save_settings`, `mysql_save_cnf`) and the "does this need a
//! restart" answer they both return.
use super::*;

/// Form values → my.cnf save. `port` is a managed key like every other one `MysqlSettings`
/// covers: the plan's rule is that it is rewritten from `config.ports.mysql` on every save, full
/// stop. A drifted live port (a raw edit, or an earlier save that was never reloaded) is exactly
/// what this call corrects, not something it should preserve.
pub(crate) fn save_settings_blocking(
    ctx: &InstallCtx,
    settings: &MysqlSettings,
) -> AppResult<String> {
    let (installed, series) = active(ctx)?;
    let bins = bins_for(&installed.path);
    let port = ctx.config.get().ports.mysql;
    save_settings(&ctx.paths, &bins.mysqld, &series, port, settings)
}

pub(crate) fn save_cnf_blocking(ctx: &InstallCtx, text: &str) -> AppResult<String> {
    let (installed, series) = active(ctx)?;
    let bins = bins_for(&installed.path);
    save_cnf(&ctx.paths, &bins.mysqld, &series, text)
}

/// `Starting` counts as much as `Running`: by the time a supervisor slot reaches `Starting`,
/// mysqld has already read my.cnf (the file is on its argv from the moment it's spawned), so a
/// save made while it's still coming up is exactly as stale as one made while fully `Running`.
/// Only `Stopped`/`Stopping`/`Failed`, and no slot at all, mean nothing needs restarting
/// (review M9).
pub(super) fn restart_required(state: Option<ServiceState>) -> bool {
    matches!(state, Some(ServiceState::Starting | ServiceState::Running))
}

/// The active series' current supervisor state (not just whether it's fully `Running`) — used by
/// `finish` to decide whether a config save needs a restart. `None` when nothing is installed or
/// no slot has been registered yet.
fn active_series_state(state: &AppState, ctx: &InstallCtx) -> Option<ServiceState> {
    let series = active_series(ctx)?;
    state
        .supervisor()
        .ok()?
        .status(&service_id(&series))
        .map(|st| st.state)
}

/// The view's own `running` stays strictly `state == Running` (see `is_running`, above) — this
/// only widens what counts as "a save needs a restart".
pub(super) async fn finish(state: &AppState, output: String) -> AppResult<MysqlSaveResult> {
    let view = current_view(state).await?;
    let ctx = state.install_ctx()?;
    let restart_required = restart_required(active_series_state(state, &ctx));
    Ok(MysqlSaveResult {
        view,
        output,
        restart_required,
    })
}
