//! Listing, creating and dropping databases — and the gate that refuses all three while
//! the active series is not fully `Running`.
use super::*;
use crate::core::text::msg;

/// Database commands (and a root password change, which needs a live server to run the `ALTER
/// USER` statements against) refuse to even try once the active series is not fully `Running` —
/// a half-started mysqld would otherwise fail the query itself with a confusing socket error.
pub(super) fn ensure_running(state: &AppState, ctx: &InstallCtx) -> AppResult<()> {
    let running = active_series(ctx)
        .map(|s| is_running(state, &s))
        .unwrap_or(false);
    if running {
        Ok(())
    } else {
        Err(AppError::new(
            ErrorKind::NotRunning,
            msg!("MySQL çalışmıyor", "MySQL is not running"),
        )
        .hint(msg!(
            "Servisler sayfasından MySQL'i başlat",
            "Start MySQL on the Services page"
        )))
    }
}

pub(crate) fn databases_blocking(ctx: &InstallCtx) -> AppResult<Vec<DatabaseInfo>> {
    let (installed, series) = active(ctx)?;
    let password = ctx.config.get().mysql.root_password;
    databases(&bins_for(&installed.path), &ctx.paths, &series, &password)
}

pub(crate) fn create_database_blocking(
    ctx: &InstallCtx,
    name: &str,
) -> AppResult<Vec<DatabaseInfo>> {
    let (installed, series) = active(ctx)?;
    let bins = bins_for(&installed.path);
    let password = ctx.config.get().mysql.root_password;
    create_database(&bins, &ctx.paths, &series, &password, name)?;
    databases(&bins, &ctx.paths, &series, &password)
}

pub(crate) fn drop_database_blocking(ctx: &InstallCtx, name: &str) -> AppResult<Vec<DatabaseInfo>> {
    let (installed, series) = active(ctx)?;
    let bins = bins_for(&installed.path);
    let password = ctx.config.get().mysql.root_password;
    drop_database(&bins, &ctx.paths, &series, &password, name)?;
    databases(&bins, &ctx.paths, &series, &password)
}
