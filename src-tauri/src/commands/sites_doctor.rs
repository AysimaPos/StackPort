//! The Sites page's diagnostics half (Plan 05, Task 8): one doctor pass over a site, the fixes
//! it offers, and the `.env` preview/apply pair. Every rule lives in `sites::{doctor, fixes,
//! envfile}`; this layer gathers the facts those need (MySQL's live port, what is installed,
//! what is running), hands the fix itself to `sites_fixes.rs` and long runs to the jobs
//! drawer.
use serde::Serialize;
use tauri::State;

use super::blocking;
use super::sites_view::{fallback_php, mysql_running_blocking};
use crate::core::config::AppConfig;
use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::events::SITES_CHANGED;
use crate::core::state::AppState;
use crate::core::text::msg;
use crate::installer::steps::InstallCtx;
use crate::mysql::admin::{bins_for, databases};
use crate::mysql::cnf::read_port_in;
use crate::mysql::editing::read_cnf;
use crate::process::exec::run_streaming;
use crate::services::composer::installed_composer;
use crate::services::configure::installed_php_series;
use crate::services::mysql::installed_mysql_for;
use crate::services::series_of;
use crate::sites::doctor::{self, Check, DoctorCtx, Finding, MysqlFacts};
use crate::sites::model::Site;
use crate::sites::{service, store};
use crate::ssl::ca::read_cert_info;

/// The fix dispatch lives in `sites_fixes.rs` and is re-exported here, so
/// `commands::sites_doctor::plan_fix_blocking` keeps resolving.
#[path = "sites_fixes.rs"]
mod fixes;
pub(crate) use fixes::{plan_fix_blocking, FixPlan};

/// The kind every doctor fix runs under, so the jobs drawer groups them.
const FIX_JOB_KIND: &str = "site-fix";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DoctorReport {
    pub site_id: String,
    pub findings: Vec<Finding>,
    /// RFC 3339, local time — the page shows when it last looked.
    pub checked_at: String,
}

/// The outcome of a fix.
///
/// `report` is a doctor pass taken the moment the command returns. For an **inline** fix that is
/// the state after the repair. For a **job** fix (`appKey`, `vendor`) the job has only just been
/// spawned, so it is the state *before* it — the finding is still there and `job_id` is set. The
/// frontend must therefore treat a report that comes with a `job_id` as "in progress" and re-run
/// `sites_doctor` when the job finishes, never render it as the outcome.
///
/// A second job fix requested for a site whose previous one is still running does **not** start
/// another: `job_id` then carries the id of the job that is already running.
///
/// `command` carries a shell line the **user** has to run themselves (StackPort never uses
/// `sudo`, Global Constraints).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FixResult {
    pub report: DoctorReport,
    pub job_id: Option<String>,
    pub command: Option<String>,
}

pub(super) fn lookup(ctx: &InstallCtx, id: &str) -> AppResult<(Site, AppConfig, Vec<String>)> {
    let sites = store::load(&ctx.paths)?;
    let site = store::find(&sites, id)
        .ok_or_else(|| AppError::not_found(msg!("Site bulunamadı: {id}", "Site not found: {id}")))?
        .clone();
    Ok((site, ctx.config.get(), installed_php_series(&ctx.paths)))
}

/// What the doctor cannot read from the project folder. The MySQL block is `Some` only when a
/// server is installed; its port comes from the **live** `my.cnf` (which may have drifted away
/// from `ports.mysql`), and its database list only from a server that actually answered — a
/// failed listing is logged and left as `None` so "could not ask" is never read as "missing".
/// The root password travels inside `MysqlFacts`, whose `Debug` redacts it.
pub(crate) fn doctor_ctx(
    ctx: &InstallCtx,
    config: &AppConfig,
    php_series: &[String],
    site: &Site,
    running: bool,
) -> DoctorCtx {
    let mysql =
        installed_mysql_for(&ctx.paths, config.mysql.active_version.as_deref()).map(|installed| {
            let series = series_of(&installed.version, installed.series.as_deref());
            let password = config.mysql.root_password.clone();
            let names = running
                .then(|| {
                    databases(&bins_for(&installed.path), &ctx.paths, &series, &password)
                        .map(|list| list.into_iter().map(|db| db.name).collect::<Vec<String>>())
                        .map_err(|e| {
                            log::error!("sites: the doctor could not list databases: {e}");
                        })
                        .ok()
                })
                .flatten();
            MysqlFacts {
                // `read_port_in`, not `read_port`: mysqld reads its options from
                // `[mysqld-<series>]` as well as `[mysqld]`, and the doctor proposes this very
                // number as the project's `DB_PORT` (addendum A4).
                port: read_port_in(
                    &read_cnf(&ctx.paths, &series).unwrap_or_default(),
                    Some(&series),
                )
                .unwrap_or(config.ports.mysql),
                password,
                running,
                databases: names,
            }
        });
    DoctorCtx {
        site_url: service::site_url(&ctx.paths, config, site),
        mysql,
        fallback_php: fallback_php(config, php_series),
        php_installed: php_series.to_vec(),
        composer_installed: installed_composer(&ctx.paths).is_some(),
        cert_days_left: read_cert_info(&ctx.paths.ssl_site_leaf(&site.domain))
            .ok()
            .map(|info| info.days_left),
    }
}

pub(crate) fn report_for(
    ctx: &InstallCtx,
    config: &AppConfig,
    php_series: &[String],
    site: &Site,
    running: bool,
) -> DoctorReport {
    let dctx = doctor_ctx(ctx, config, php_series, site, running);
    DoctorReport {
        site_id: site.id.clone(),
        findings: doctor::run(site, &dctx),
        checked_at: chrono::Local::now().to_rfc3339(),
    }
}

pub(crate) fn doctor_blocking(
    ctx: &InstallCtx,
    id: &str,
    running: bool,
) -> AppResult<DoctorReport> {
    let (site, config, php_series) = lookup(ctx, id)?;
    Ok(report_for(ctx, &config, &php_series, &site, running))
}

pub(crate) async fn doctor(state: &AppState, id: String) -> AppResult<DoctorReport> {
    let ctx = state.install_ctx()?;
    let sup = state.supervisor().ok();
    blocking(move || {
        let running = mysql_running_blocking(&ctx, sup.as_ref());
        doctor_blocking(&ctx, &id, running)
    })
    .await
}

pub(crate) async fn doctor_fix(state: &AppState, id: String, check: Check) -> AppResult<FixResult> {
    let _ops = state.sites_ops.lock().await;
    // While a fix job runs in the project folder, only a request for that SAME fix may join it;
    // any other fix is refused rather than answered with a job that is not doing what was asked
    // (or, for an inline fix, rewriting the `.env` the running artisan is about to write).
    let running = fixes::running_fix(&state.jobs, &id);
    if running.as_ref().is_some_and(|(_, busy)| *busy != check) {
        return Err(AppError::new(
            ErrorKind::Conflict,
            msg!(
                "Bu site için başka bir düzeltme zaten çalışıyor",
                "Another fix is already running for this site"
            ),
        )
        .hint(msg!(
            "İşler panelinden bitmesini bekle, sonra yeniden dene",
            "Wait for it to finish in the Jobs panel, then try again"
        )));
    }
    let ctx = state.install_ctx()?;
    let sup = state.supervisor().ok();
    let plan = {
        let (ctx, id, sup) = (ctx.clone(), id.clone(), sup.clone());
        blocking(move || {
            let running = mysql_running_blocking(&ctx, sup.as_ref());
            plan_fix_blocking(&ctx, &id, check, running)
        })
        .await?
    };
    let mut job_id = None;
    let mut command = None;
    match plan {
        FixPlan::Done { command: line } => {
            command = line;
            // The site's state really changed; a job has not run yet when it is spawned below.
            state.sink.emit(SITES_CHANGED, serde_json::json!({}));
        }
        FixPlan::Job { title, spec } => {
            // One fix job per site. `sites_ops` only serialises the *commands*, and a job fix
            // returns the moment the job is spawned — so without this a second click while
            // `composer install` is still running would start a second one in the same
            // `vendor/`, or a second `key:generate` over the same `.env`. The running job's id
            // comes back instead, which is exactly what the page needs to keep waiting on.
            job_id = Some(match running {
                Some((running, _)) => running,
                None => {
                    let reservation = fixes::reserve_fix(&id, check);
                    let token = reservation.token();
                    let spawned = state
                        .jobs
                        .spawn(FIX_JOB_KIND, &title, move |job| async move {
                            // Moved in, so the claim is released when this future ends — on success,
                            // on failure and while unwinding from a panic.
                            let _reservation = reservation;
                            run_streaming(&spec, &job).await
                        });
                    fixes::attach_fix_job(&id, token, &spawned);
                    spawned
                }
            });
        }
    }
    let report = blocking(move || {
        let running = mysql_running_blocking(&ctx, sup.as_ref());
        doctor_blocking(&ctx, &id, running)
    })
    .await?;
    Ok(FixResult {
        report,
        job_id,
        command,
    })
}

#[tauri::command]
pub async fn sites_doctor(state: State<'_, AppState>, id: String) -> AppResult<DoctorReport> {
    doctor(&state, id).await
}

#[tauri::command]
pub async fn sites_doctor_fix(
    state: State<'_, AppState>,
    id: String,
    check: Check,
) -> AppResult<FixResult> {
    doctor_fix(&state, id, check).await
}
