//! `mysql_get_view`'s body: one blocking pass over the config, the live my.cnf, the
//! datadir size and — only while the server is running — a database listing.
use super::*;
use crate::core::text::msg;

/// Everything the MySQL page shows. Blocking (file reads, datadir size, and — only while
/// `running` — a live database listing).
///
/// `started_at` is the `mysql-<series>` slot's start time, or `None` when nothing is running:
/// the caller reads it off the supervisor, because a `…_blocking` body has no `AppState`.
pub(crate) fn view_blocking(
    ctx: &InstallCtx,
    running: bool,
    started_at: Option<&str>,
) -> AppResult<MysqlView> {
    let config = ctx.config.get();
    let configured_port = config.ports.mysql;
    let phpmyadmin_url = crate::services::phpmyadmin::installed_phpmyadmin(&ctx.paths)
        .map(|_| crate::services::phpmyadmin::site_url(config.ports.http));
    let Some(installed) = installed_mysql_for(&ctx.paths, configured_series(ctx).as_deref()) else {
        return Ok(MysqlView {
            installed: false,
            series: None,
            version: None,
            running: false,
            port: configured_port,
            data_dir_size: 0,
            connection: connection(configured_port, &config.mysql.root_password, &ctx.paths),
            cnf_path: String::new(),
            cnf: String::new(),
            settings: MysqlSettings::default(),
            databases: None,
            databases_error: None,
            phpmyadmin_url,
            // Nothing installed, so there is no my.cnf to be newer than anything.
            restart_required: false,
        });
    };
    let series = series_of(&installed.version, installed.series.as_deref());
    let cnf = read_cnf(&ctx.paths, &series).unwrap_or_default();
    // The port mysqld actually binds (`[mysqld] port` in the live my.cnf) can drift from
    // `config.ports.mysql` after a raw edit or a save that has not been reloaded yet — this is
    // what both the connection panel and the .env snippet must show, mirroring `MysqlRuntime`.
    let port = read_port_in(&cnf, Some(&series)).unwrap_or(configured_port);
    let bins = bins_for(&installed.path);
    // A failed listing (server still warming up, a wrong password, a transient socket hiccup)
    // must not take the whole page down — mirrors `commands/php.rs`'s `php -m` fallback.
    // `AppError`'s `Display` is just `message` (a fixed sentence, never `details`), so
    // `{e}` here cannot leak the password used to reach the server. The status card already
    // says "Çalışıyor" while this runs, so a failure here needs its own reason on the page
    // instead of the generic "MySQL'i başlat" every other `None` renders as (review I4).
    let (databases, databases_error) = if running {
        match databases(&bins, &ctx.paths, &series, &config.mysql.root_password) {
            Ok(list) => (Some(list), None),
            Err(e) => {
                log::warn!("mysql {series}: database listing failed: {e}");
                // By far the likeliest cause is a stored password that no longer matches the
                // server — after a purge-reinstall (review I3), a password changed through
                // phpMyAdmin or the `bin/mysql` shim, or a copied-in datadir. Name that
                // explicitly instead of making the user guess from a generic failure. Any other
                // cause keeps the error's own hint. `details` (raw client/server stdout+stderr)
                // is never copied into the view.
                let password_mismatch = e
                    .details
                    .as_deref()
                    .is_some_and(|d| d.contains("Access denied"));
                let message = e.message;
                let hint = if password_mismatch {
                    Some(msg!(
                        "Kayıtlı root şifresi sunucudakiyle eşleşmiyor olabilir. MySQL'i durdurup \
                         Şifreyi sıfırla bölümünden yeni şifre belirle.",
                        "The saved root password may not match the one on the server. Stop MySQL \
                         and set a new password under Reset password."
                    ))
                } else {
                    e.hint
                };
                (None, Some(ViewError { message, hint }))
            }
        }
    } else {
        (None, None)
    };
    Ok(MysqlView {
        installed: true,
        series: Some(series.clone()),
        version: Some(installed.version.clone()),
        running,
        port,
        data_dir_size: datadir_size(&ctx.paths, &series),
        connection: connection(port, &config.mysql.root_password, &ctx.paths),
        cnf_path: ctx.paths.mysql_cnf(&series).display().to_string(),
        settings: read_settings(&cnf, Some(&series)),
        cnf,
        databases,
        databases_error,
        phpmyadmin_url,
        restart_required: crate::core::restartflag::config_newer_than_start(
            &ctx.paths.mysql_cnf(&series),
            started_at,
        ),
    })
}
