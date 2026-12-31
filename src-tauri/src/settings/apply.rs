//! Executor: saves a validated change and carries out its consequences in order.
//!
//! The configuration is already stored by the time anything here runs (see the plan's ordering
//! rule), so every failure is reported as *pending* rather than rolled back: the saved file
//! stays the single truth, and the page says exactly what did not happen.
//!
//! **The caller already holds `AppState::sites_ops`** and nothing here may take it again:
//! `tokio::sync::Mutex` is not re-entrant, so a second acquisition on the same task deadlocks in
//! silence. `commands::settings::update_checked` takes the guard once, for the whole command, and
//! `apply` therefore reaches `configure_all` through plain `commands::blocking` — never through
//! `commands::blocking_under_sites_lock`.
use std::path::Path;
use std::sync::Arc;

use serde::Serialize;

use crate::core::config::AppConfig;
use crate::core::errors::{AppResult, ErrorKind};
use crate::core::state::{AppState, RuntimeCtx};
use crate::core::text::{Pair, Text};
use crate::dns::resolver::{resolver_state, ResolverState, BUILTIN_TLD};
use crate::services::configure::configure_all;
use crate::services::runtime::{ServiceState, ServiceStatus};
use crate::services::series_of;
use crate::settings::consequences::{Consequence, ConsequenceFacts, ConsequenceKind};

/// What the Settings and MySQL pages both say instead: restarting the user's database behind
/// their back is not this command's call (controller ruling Q5).
///
/// It opens with the *consequence* rather than the instruction (ruling A2-4). `MysqlCnfPort`
/// runs first and re-renders phpMyAdmin from the **target** port — the one it will need — while
/// mysqld is still bound to the old one, so phpMyAdmin cannot connect until the restart the
/// plan is already asking for. Saying only "restart MySQL" left the user to discover that on
/// their own, from a phpMyAdmin that had simply stopped working.
///
/// The card's own title already says *that* a restart is due (`settings.consequenceMysqlRestartNeeded`
/// = "MySQL'i yeniden başlatman gerekir"), so the reason under it adds the why and the where and
/// does not repeat the verb (fix round 1, M5).
const RESTART_MYSQL: Pair = Pair(
    "phpMyAdmin yeniden başlatmadan sonra bağlanır; Servisler sayfasından yeniden başlat",
    "phpMyAdmin connects after a restart; restart it on the Services page",
);

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingConsequence {
    pub kind: ConsequenceKind,
    /// The message of whatever went wrong.
    pub reason: Text,
    /// The user declined a password dialog — expected, not a failure.
    pub cancelled: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplyOutcome {
    pub applied: Vec<ConsequenceKind>,
    pub pending: Vec<PendingConsequence>,
}

impl ApplyOutcome {
    fn record(&mut self, kind: ConsequenceKind, outcome: crate::core::errors::AppResult<()>) {
        match outcome {
            Ok(()) => self.applied.push(kind),
            Err(e) => {
                log::warn!("settings: {kind:?} could not be applied: {e}");
                self.pending.push(PendingConsequence {
                    kind,
                    cancelled: matches!(e.kind, ErrorKind::AdminCancelled | ErrorKind::Cancelled),
                    reason: e.message,
                });
            }
        }
    }
    /// A consequence nothing was done about, reported truthfully rather than as "uygulandı".
    fn defer(&mut self, kind: ConsequenceKind, reason: impl Into<Text>) {
        self.pending.push(PendingConsequence {
            kind,
            reason: reason.into(),
            cancelled: false,
        });
    }
}

/// The in-memory half of [`facts`]: the `Arc`s and the status snapshot, each a short lock and
/// no filesystem at all, taken off `AppState` on whatever thread the caller is on.
///
/// It exists so the *other* half can move: everything here is `Send + 'static`, so
/// `facts_of(FactsSources::of(state), dir)` fits inside a `commands::blocking` body, which a
/// closure capturing `&AppState` never could.
pub struct FactsSources {
    rt: Arc<RuntimeCtx>,
    statuses: Vec<ServiceStatus>,
    dns_running: bool,
}

impl FactsSources {
    /// `None` when there is no runtime yet — the setup wizard has not finished, and there are
    /// no facts to state.
    pub fn of(state: &AppState) -> Option<Self> {
        Some(Self {
            rt: state.runtime().ok()?,
            statuses: state.supervisor().map(|s| s.list()).unwrap_or_default(),
            dns_running: state.dns().map(|d| d.is_running()).unwrap_or(false),
        })
    }
}

/// What [`crate::settings::consequences::plan`] needs to know.
///
/// **This touches the filesystem** — `installed_nginx` and `installed_mysql_for` each walk
/// `services/`, and `resolver_state` reads one file per TLD — so both call sites in
/// `commands/settings.rs` (`settings_preview` and `update_checked`) run it inside a
/// `commands::blocking` body (addendum A8). `None` sources means no runtime: the empty fact
/// set, which is what the whole function used to answer in that case.
pub fn facts_of(sources: Option<FactsSources>, resolver_dir: &Path) -> ConsequenceFacts {
    let Some(FactsSources {
        rt,
        statuses,
        dns_running,
    }) = sources
    else {
        return ConsequenceFacts::default();
    };
    let config = rt.config.get();
    let running = |id: &str| {
        statuses
            .iter()
            .any(|s| s.id == id && s.state == ServiceState::Running)
    };
    ConsequenceFacts {
        nginx_installed: crate::services::nginx::installed_nginx(&rt.paths).is_some(),
        nginx_running: running(crate::services::nginx::NGINX_ID),
        mysql_installed: crate::services::mysql::installed_mysql_for(
            &rt.paths,
            config.mysql.active_version.as_deref(),
        )
        .is_some(),
        mysql_running: statuses
            .iter()
            .any(|s| s.id.starts_with("mysql-") && s.state == ServiceState::Running),
        dns_running,
        installed_resolver_tlds: config
            .tlds
            .iter()
            .filter(|tld| *tld != BUILTIN_TLD)
            .filter(|tld| {
                matches!(
                    resolver_state(resolver_dir, tld, config.ports.dns),
                    ResolverState::Ok | ResolverState::Stale { .. }
                )
            })
            .cloned()
            .collect(),
    }
}

/// Test convenience only: [`facts_of`] over the whole state. Production never calls this —
/// both command sites gather through `facts_of` inside `commands::blocking`, because the
/// resolver-state reads touch the filesystem (Plan 07, Task 11 A8).
#[cfg(test)]
pub(crate) fn facts(state: &AppState, resolver_dir: &Path) -> ConsequenceFacts {
    facts_of(FactsSources::of(state), resolver_dir)
}

fn mysql_series(config: &AppConfig, state: &AppState) -> Option<String> {
    let rt = state.runtime().ok()?;
    let installed = crate::services::mysql::installed_mysql_for(
        &rt.paths,
        config.mysql.active_version.as_deref(),
    )?;
    Some(series_of(&installed.version, installed.series.as_deref()))
}

/// After a language change: the comments and the default page StackPort writes say the same in
/// the new language. Nothing works differently because of them, so a failure is only logged; the
/// next configuration pass writes the same files anyway.
pub async fn reword(state: &AppState) {
    let result: AppResult<()> = async {
        let ctx = state.install_ctx()?;
        let outcome = crate::commands::blocking(move || configure_all(&ctx)).await?;
        if outcome.site_certs_issued {
            crate::commands::reload_nginx_and_log(state, "the language change").await?;
        }
        Ok(())
    }
    .await;
    if let Err(e) = result {
        log::warn!("the generated files still have the previous language: {e}");
    }
}

/// Carries out `list`. The order here is not the order the modal showed: the one step that can
/// open a password dialog goes last, so nothing else waits behind it.
pub async fn apply(state: &AppState, resolver_dir: &Path, list: &[Consequence]) -> ApplyOutcome {
    let mut outcome = ApplyOutcome::default();
    let has = |kind: ConsequenceKind| list.iter().any(|c| c.kind == kind);

    if has(ConsequenceKind::MysqlCnfPort) {
        let result = async {
            let ctx = state.install_ctx()?;
            let config = ctx.config.get();
            let Some(series) = mysql_series(&config, state) else {
                return Ok(());
            };
            let port = config.ports.mysql;
            // Addendum A1: phpMyAdmin's `config.inc.php` carries the same port, and a
            // MySQL-port-only change re-renders nothing else — so it is rewritten here, inside
            // the same blocking closure. The sites lock is already held by the caller; it is
            // never taken again (module doc).
            crate::commands::blocking(move || {
                crate::mysql::cnf::sync_port(&ctx.paths, &series, port)?;
                if let Some(pma) = crate::services::phpmyadmin::installed_phpmyadmin(&ctx.paths) {
                    crate::services::phpmyadmin::write_config(&ctx, &pma)?;
                }
                Ok(())
            })
            .await
        }
        .await;
        outcome.record(ConsequenceKind::MysqlCnfPort, result);
    }
    if has(ConsequenceKind::MysqlRestartNeeded) {
        // Informational, and nothing was done — so it is `pending`, not `applied` (Q5).
        outcome.defer(ConsequenceKind::MysqlRestartNeeded, RESTART_MYSQL);
    }
    // `CertificateReissue` is deliberately **not** here (ruling R2): `guard_tld_patch` refuses
    // every `tlds` patch at both callers, so no real plan can carry it, and the arm that used to
    // re-render nginx on its behalf was dead code claiming work nobody asked for. The variant
    // survives as a planner preview only — see `ConsequenceKind::CertificateReissue`.
    if has(ConsequenceKind::NginxRerender) {
        let result = async {
            let ctx = state.install_ctx()?;
            // Plain `blocking`, never `blocking_under_sites_lock`: the guard is already held by
            // `update_checked` for the whole command (module doc). `configure_all` returns a
            // `ConfigureOutcome`; its `site_certs_issued` needs no wiring here because the reload
            // below is unconditional.
            crate::commands::blocking(move || configure_all(&ctx).map(|_| ())).await?;
            // The reload half only: the render above stays here, under the caller's guard
            // (addendum A1). A failed reload is the caller's answer, not a log line.
            crate::commands::reload_nginx_and_log(state, "the settings change").await?;
            Ok(())
        }
        .await;
        outcome.record(ConsequenceKind::NginxRerender, result);
    }
    if has(ConsequenceKind::PhpShimRerender) {
        let result = async {
            let rt = state.runtime()?;
            let config = rt.config.get();
            let paths = rt.paths.clone();
            crate::commands::blocking(move || {
                let installed = <crate::services::php::PhpPackage as crate::services::traits::Package>::installed(
                    &crate::services::php::PhpPackage,
                    &paths,
                );
                crate::shell::shims::render_shims(&paths, &config, &installed)
            })
            .await
        }
        .await;
        outcome.record(ConsequenceKind::PhpShimRerender, result);
    }
    if has(ConsequenceKind::DnsRestart) {
        let result = match state.dns() {
            Ok(dns) => match dns.is_running() {
                // Not running: the new port is picked up at the next start, nothing to do.
                false => Ok(()),
                true => dns.restart().await.map(|_| ()),
            },
            Err(e) => Err(e),
        };
        outcome.record(ConsequenceKind::DnsRestart, result);
    }
    if has(ConsequenceKind::ResolverRewrite) {
        // Last: this is the step that opens macOS's password dialog.
        let result = async {
            let ctx = state.install_ctx()?;
            let runner = state.runner.clone();
            let dir = resolver_dir.to_path_buf();
            crate::commands::blocking(move || {
                crate::commands::dns::install_resolvers_blocking(&ctx, runner.as_ref(), &dir)
            })
            .await
        }
        .await;
        outcome.record(ConsequenceKind::ResolverRewrite, result);
    }
    outcome
}

#[cfg(test)]
#[path = "apply_tests.rs"]
mod tests;
