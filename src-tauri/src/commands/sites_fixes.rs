//! What a doctor fix actually does (Plan 05, Task 8): the dispatch that turns a `Check` into
//! either a repair carried out on the spot or a command for the jobs drawer, and the PHP such a
//! command runs under. Split out of `sites_doctor.rs` to keep that file under the project's
//! ~300-line guideline (CLAUDE.md §4.1); it attaches this with `#[path]` and re-exports
//! [`FixPlan`] and [`plan_fix_blocking`], so every existing
//! `commands::sites_doctor::plan_fix_blocking` path keeps resolving. The "one fix job per site"
//! bookkeeping at the bottom lives here for the same reason: it is about fixes, not diagnostics.
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

// `super` is `commands::sites_doctor` (this file is attached from there with `#[path]`), so the
// sibling command modules are one level further up.
use super::{doctor_ctx, lookup};
use crate::commands::sites_env::{load_env_for_edit, rewrite_env};
use crate::commands::sites_view::fallback_php;
use crate::core::config::AppConfig;
use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::jobs::JobManager;
use crate::core::text::{msg, Pair};
use crate::installer::steps::InstallCtx;
use crate::mysql::admin::{bins_for, create_database};
use crate::php::editing::php_binaries;
use crate::process::exec::ExecSpec;
use crate::services::composer::{installed_composer, PHAR};
use crate::services::mysql::installed_mysql_for;
use crate::services::series_of;
use crate::sites::doctor::{self, Check};
use crate::sites::envfile;
use crate::sites::fixes;
use crate::sites::model::{effective_series, Site};

/// The one wording for a check `sites_doctor_fix` cannot repair.
pub(crate) const NO_FIX: Pair = Pair(
    "Bu kontrol için otomatik düzeltme yok",
    "There is no automatic fix for this check",
);

/// What [`plan_fix_blocking`] decided: either it has already repaired the site, or it prepared a
/// command for the jobs drawer (which needs the async runtime and therefore cannot run here).
pub(crate) enum FixPlan {
    Done { command: Option<String> },
    Job { title: String, spec: ExecSpec },
}

/// The PHP a fix runs under: the site's effective series and that series' `php` binary.
fn php_for(
    ctx: &InstallCtx,
    config: &AppConfig,
    php_series: &[String],
    site: &Site,
) -> AppResult<(String, std::path::PathBuf)> {
    let series = effective_series(
        site,
        php_series,
        fallback_php(config, php_series).as_deref(),
    )
    .ok_or_else(|| {
        AppError::new(
            ErrorKind::NotInstalled,
            msg!("Kurulu bir PHP sürümü yok", "No PHP version is installed"),
        )
        .hint(msg!(
            "Servisler sayfasından bir PHP sürümü kur",
            "Install a PHP version on the Services page"
        ))
    })?;
    let php = php_binaries(&ctx.paths, &series)?.php;
    Ok((series, php))
}

/// Carries out everything a fix can do off the async runtime, or prepares the command a long
/// one needs.
///
/// `Check::is_fixable` is the gate, and it is the **only** thing that decides whether a repair
/// exists: the match below can then never quietly disagree with the enum's own answer (which is
/// also what `Finding.fixable` is derived from, so the button the user sees and the command
/// behind it come from one fact). The catch-all arm stays as a second net, so a variant that
/// `is_fixable` newly says yes to but nobody has taught a repair still fails loudly instead of
/// falling through.
pub(crate) fn plan_fix_blocking(
    ctx: &InstallCtx,
    id: &str,
    check: Check,
    running: bool,
) -> AppResult<FixPlan> {
    if !check.is_fixable() {
        return Err(AppError::invalid(NO_FIX));
    }
    let (site, config, php_series) = lookup(ctx, id)?;
    match check {
        Check::Env => {
            envfile::copy_example(&site.path)?;
            Ok(FixPlan::Done { command: None })
        }
        Check::Permissions => {
            let report = fixes::fix_permissions(&site.path)?;
            // Only the owner can `chown`; StackPort hands the line over instead of running it.
            let command = (!report.foreign.is_empty()).then(|| fixes::chown_command(&site.path));
            Ok(FixPlan::Done { command })
        }
        Check::AppUrl => {
            let dctx = doctor_ctx(ctx, &config, &php_series, &site, running);
            rewrite_env(&ctx.paths, &site, &doctor::desired_app_url(&dctx))?;
            Ok(FixPlan::Done { command: None })
        }
        Check::Database => {
            let dctx = doctor_ctx(ctx, &config, &php_series, &site, running);
            let text = load_env_for_edit(&site)?;
            rewrite_env(
                &ctx.paths,
                &site,
                &doctor::desired_database(&site, &dctx, &text),
            )?;
            Ok(FixPlan::Done { command: None })
        }
        Check::DatabaseMissing => {
            if !running {
                return Err(AppError::new(
                    ErrorKind::NotRunning,
                    msg!("MySQL çalışmıyor", "MySQL is not running"),
                )
                .hint(msg!(
                    "Servisler sayfasından MySQL'i başlat",
                    "Start MySQL on the Services page"
                )));
            }
            let installed = installed_mysql_for(&ctx.paths, config.mysql.active_version.as_deref())
                .ok_or_else(|| {
                    AppError::new(
                        ErrorKind::NotInstalled,
                        msg!("MySQL kurulu değil", "MySQL is not installed"),
                    )
                })?;
            let series = series_of(&installed.version, installed.series.as_deref());
            let text = load_env_for_edit(&site)?;
            // `create_database` guards the name itself, so nothing built from `.env` reaches
            // SQL unchecked; the password only ever travels through the client's stdin.
            create_database(
                &bins_for(&installed.path),
                &ctx.paths,
                &series,
                &config.mysql.root_password,
                &doctor::effective_database(&site, &text),
            )?;
            Ok(FixPlan::Done { command: None })
        }
        Check::AppKey => {
            let (series, php) = php_for(ctx, &config, &php_series, &site)?;
            Ok(FixPlan::Job {
                title: format!("{}: php artisan key:generate", site.domain),
                spec: fixes::artisan_spec(
                    &ctx.paths,
                    &site,
                    &php,
                    &series,
                    &["key:generate", "--force"],
                ),
            })
        }
        Check::Vendor => {
            let composer = installed_composer(&ctx.paths).ok_or_else(|| {
                AppError::new(
                    ErrorKind::NotInstalled,
                    msg!("Composer kurulu değil", "Composer is not installed"),
                )
                .hint(msg!(
                    "Servisler sayfasından Composer'ı kur",
                    "Install Composer on the Services page"
                ))
            })?;
            let (series, php) = php_for(ctx, &config, &php_series, &site)?;
            Ok(FixPlan::Job {
                title: format!("{}: composer install", site.domain),
                spec: fixes::composer_install_spec(
                    &ctx.paths,
                    &site,
                    &php,
                    &composer.path.join(PHAR),
                    &series,
                ),
            })
        }
        _ => Err(AppError::invalid(NO_FIX)),
    }
}

// ---- one fix job per site ----

/// The fix job a site currently has in flight. `JobManager` tracks jobs by their own id and
/// carries no site key of its own, so this map — beside the command state, not inside it — is the
/// one place that answers "does this site already have a `composer install` running?".
///
/// A `std::sync::Mutex`: every section under it is a map lookup with no `.await` anywhere inside
/// (CLAUDE.md §4.3). The entry is released by [`FixReservation`]'s `Drop`, which runs when the
/// job's future finishes, fails **or** unwinds from a panic.
fn running_fixes() -> &'static Mutex<HashMap<String, Reservation>> {
    static RUNNING: OnceLock<Mutex<HashMap<String, Reservation>>> = OnceLock::new();
    RUNNING.get_or_init(|| Mutex::new(HashMap::new()))
}

#[derive(Debug, Clone)]
struct Reservation {
    /// Distinguishes two reservations for the same site, so a late `Drop` from an older one can
    /// never release a newer one's claim.
    token: u64,
    /// `None` only inside `doctor_fix`'s own critical section, between reserving and learning the
    /// id `JobManager::spawn` handed back.
    job_id: Option<String>,
    /// Which fix the job is: a request for the SAME check joins the running job, a request for
    /// any other check is refused while it runs (both touch the same project folder).
    check: Check,
}

/// The claim a running fix job holds on its site. Dropping it releases the claim — and it is
/// moved into the job's own future, so that happens exactly when the job stops running, however
/// it stops.
pub(crate) struct FixReservation {
    site_id: String,
    token: u64,
}

impl FixReservation {
    /// The token this claim was made with, so the caller can complete it after `spawn` has moved
    /// the guard itself into the job's future.
    pub(crate) fn token(&self) -> u64 {
        self.token
    }
}

impl Drop for FixReservation {
    fn drop(&mut self) {
        if let Ok(mut map) = running_fixes().lock() {
            if map.get(&self.site_id).map(|r| r.token) == Some(self.token) {
                map.remove(&self.site_id);
            }
        }
    }
}

/// The fix job `site_id` still has running, if any: its id and the check it repairs.
///
/// The `JobManager` is asked as well: a claim whose job the manager already reports as finished
/// (a `Drop` that could not take the lock, say) is stale and must not block the site forever.
pub(crate) fn running_fix(jobs: &JobManager, site_id: &str) -> Option<(String, Check)> {
    let (job_id, check) = {
        let map = running_fixes().lock().ok()?;
        let entry = map.get(site_id)?;
        (entry.job_id.clone()?, entry.check)
    };
    jobs.get(&job_id)
        .filter(|info| !info.status.is_finished())
        .map(|_| (job_id, check))
}

/// Claims `site_id` for a fix job that is about to be spawned. The caller holds `sites_ops`, so
/// no second `doctor_fix` can observe the half-filled reservation this leaves behind.
pub(crate) fn reserve_fix(site_id: &str, check: Check) -> FixReservation {
    static NEXT_TOKEN: AtomicU64 = AtomicU64::new(1);
    let token = NEXT_TOKEN.fetch_add(1, Ordering::Relaxed);
    if let Ok(mut map) = running_fixes().lock() {
        map.insert(
            site_id.to_string(),
            Reservation {
                token,
                job_id: None,
                check,
            },
        );
    }
    FixReservation {
        site_id: site_id.to_string(),
        token,
    }
}

/// Completes the reservation `token` made for `site_id` with the id `JobManager::spawn` returned.
pub(crate) fn attach_fix_job(site_id: &str, token: u64, job_id: &str) {
    if let Ok(mut map) = running_fixes().lock() {
        if let Some(entry) = map.get_mut(site_id) {
            if entry.token == token {
                entry.job_id = Some(job_id.to_string());
            }
        }
    }
}
