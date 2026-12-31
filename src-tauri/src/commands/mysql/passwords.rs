//! Changing the root password (authenticated) and resetting it (a one-shot server), plus
//! the phpMyAdmin re-render both of them end with.
use super::*;
use crate::commands::blocking_under_sites_lock;
use crate::core::text::msg;
use crate::mysql::redact::MIN_REDACT_LEN;

/// Both a `current` and a `new` MySQL password travel through a `[client]` defaults file
/// (`mysql::admin`) and, on reset, `new` also through a single-quoted SQL literal on disk — a raw
/// control character (a newline especially) in either would corrupt the file or the statement in
/// ways the existing escaping does not cover. Checked before either password path touches the
/// model.
///
/// This is the whole rule for `current`: a datadir initialised outside StackPort may
/// legitimately have a four-character root password, and refusing it here would make change and
/// reset unusable exactly when they are needed.
fn validate_password(password: &str) -> AppResult<()> {
    if password.chars().any(|c| c.is_control()) {
        return Err(AppError::invalid(msg!(
            "Şifre kontrol karakteri içeremez",
            "The password cannot contain control characters"
        )));
    }
    Ok(())
}

/// The extra rule a **new** password has to pass: at least [`MIN_REDACT_LEN`] characters.
///
/// Not a strength policy — a length StackPort can keep its own promises at. Below it,
/// `mysql::redact::redact_password` deliberately does nothing (a four-character needle would
/// blank unrelated text), so a failing statement that echoes the password back reaches
/// `AppError.details` — and `mysql::reset::reset_failed` puts the reset.log tail, which can
/// carry `IDENTIFIED BY '1234'`, straight into `details`, which the UI renders. Refusing the
/// short password at the door is what makes the redaction rule honest.
///
/// An empty new password stays allowed: that is "no password", not a short one, and it is what
/// a freshly initialised datadir already has.
fn validate_new_password(password: &str) -> AppResult<()> {
    validate_password(password)?;
    if !password.is_empty() && password.chars().count() < MIN_REDACT_LEN {
        return Err(AppError::invalid(msg!(
            "Şifre en az 6 karakter olmalı",
            "The password must be at least 6 characters"
        ))
        .hint(msg!(
            "Kısa bir şifre hata mesajlarından temizlenemiyor",
            "A short password cannot be removed from error messages"
        )));
    }
    Ok(())
}

/// A `current` that does not match the stored password is still handed to the server — it
/// decides — so the config store's password is only replaced once the change has succeeded. A
/// `configure_all` failure *after* that (re-rendering phpMyAdmin's `config.inc.php`) is logged,
/// not propagated: the password is already changed and persisted at that point, so reporting the
/// whole operation as failed would be a lie — the caller still emits `SETTINGS_CHANGED` and
/// returns the fresh view.
///
/// Returns `true` when that re-render also (re)issued a site certificate — spec §4.8's renewal
/// pass runs inside `configure_all`, and a nginx that is already running holds the certificate
/// file it read at start, so the caller has to reload it. The caller holds `sites_ops`
/// (review I1).
pub(crate) fn change_password_blocking(
    ctx: &InstallCtx,
    current: &str,
    new: &str,
) -> AppResult<bool> {
    validate_password(current)?;
    validate_new_password(new)?;
    let (installed, series) = active(ctx)?;
    change_root_password(
        &bins_for(&installed.path),
        &ctx.paths,
        &series,
        current,
        new,
    )?;
    ctx.config
        .update(|c| c.mysql.root_password = new.to_string())?;
    Ok(rerender(ctx))
}

/// Same `configure_all`-failure handling as `change_password_blocking`: logged, not propagated —
/// the reset already succeeded and was persisted by the time `configure_all` runs. Same `true`
/// meaning too.
pub(crate) fn reset_password_blocking(ctx: &InstallCtx, new: &str) -> AppResult<bool> {
    validate_new_password(new)?;
    let (installed, series) = active(ctx)?;
    reset_root_password(&bins_for(&installed.path), &ctx.paths, &series, new)?;
    ctx.config
        .update(|c| c.mysql.root_password = new.to_string())?;
    Ok(rerender(ctx))
}

/// phpMyAdmin's `config.inc.php` carries the root password, so it is re-rendered after every
/// change. `true` when the same pass (re)issued a site certificate — see
/// [`change_password_blocking`].
fn rerender(ctx: &InstallCtx) -> bool {
    match configure_all(ctx) {
        Ok(outcome) => outcome.site_certs_issued,
        Err(e) => {
            log::error!("mysql: password persisted but configure_all failed: {e}");
            false
        }
    }
}

/// The testable body of `mysql_change_root_password` — a bare `&AppState` can be constructed
/// directly in a unit test, unlike a `tauri::State`, which only the Tauri runtime can hand out.
pub(super) async fn change_root_password_checked(
    state: &AppState,
    current: String,
    new: String,
) -> AppResult<MysqlView> {
    let ctx = state.install_ctx()?;
    ensure_running(state, &ctx)?;
    let certs_issued = blocking_under_sites_lock(&state.sites_ops, move || {
        change_password_blocking(&ctx, &current, &new)
    })
    .await?;
    state.sink.emit(SETTINGS_CHANGED, serde_json::json!({}));
    reload_nginx_if_certs_issued(state, certs_issued).await;
    current_view(state).await
}

/// A certificate a running nginx never re-reads is not a renewal: `configure_all` runs spec
/// §4.8's renewal pass, so a password change that happened to cross a site certificate's
/// 30-day mark has to hand the new file to a nginx that is already serving the old one. A
/// failed reload belongs on the service card — the password change itself has succeeded.
async fn reload_nginx_if_certs_issued(state: &AppState, certs_issued: bool) {
    if !certs_issued {
        return;
    }
    // The shared helper (`commands::reload_nginx_and_log`), not a fourth hand-rolled copy of
    // "ask for the supervisor, reload if nginx is running, log what it was for". The error is
    // discarded on purpose: the password change itself has succeeded, and the helper has
    // already logged and put it on the service card.
    let _ = crate::commands::reload_nginx_and_log(state, "a renewed site certificate").await;
}

/// The testable body of `mysql_reset_root_password`, for the same reason
/// [`change_root_password_checked`] has one.
///
/// The one-shot `mysqld --init-file` underneath reuses the supervised server's datadir and
/// socket, so it runs inside [`Supervisor::run_while_stopped`]: that refuses a *live* slot
/// (`Starting`/`Running`/`Stopping`) — a `Failed` one counts as stopped, which is exactly when
/// a reset is most likely to be wanted — **and** holds the supervisor's `ops` lock. Checking
/// "is it running?" up front only narrowed the window in which an autostart, a tray click or a
/// Services-page start could land on top of the one-shot; holding the lock closes it, and two
/// servers on one InnoDB data directory is how a data directory is corrupted.
///
/// `mysql::reset` re-checks `my.cnf`'s own `pid-file` underneath that, for a server the
/// supervisor never knew about at all.
pub(super) async fn reset_root_password_checked(
    state: &AppState,
    new: String,
) -> AppResult<MysqlView> {
    let ctx = state.install_ctx()?;
    let slot = active_series(&ctx).map(|series| service_id(&series));
    let supervisor = state.supervisor()?;
    let certs_issued = blocking_under_sites_lock(&state.sites_ops, move || match slot {
        Some(id) => supervisor.run_while_stopped(&id, || reset_password_blocking(&ctx, &new)),
        // Nothing installed, so there is no slot to guard — `reset_password_blocking` answers
        // with `NotInstalled` itself rather than being told so by the supervisor.
        None => reset_password_blocking(&ctx, &new),
    })
    .await?;
    state.sink.emit(SETTINGS_CHANGED, serde_json::json!({}));
    reload_nginx_if_certs_issued(state, certs_issued).await;
    current_view(state).await
}
