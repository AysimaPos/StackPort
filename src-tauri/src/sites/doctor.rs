//! Per-site diagnostics (spec §3.5): what is wrong with a checkout and which of it StackPort
//! may repair. Pure apart from reading the project folder, so the whole table is unit-tested
//! against temp trees. The wire types live in `doctor_types.rs`, re-exported below so every
//! `sites::doctor::{Check, Finding, DoctorCtx, ...}` path used elsewhere keeps resolving.
#[path = "doctor_types.rs"]
mod types;
pub use types::*;

/// The `laravel.log` scan and its finding.
#[path = "doctor_log.rs"]
mod logscan;
use logscan::laravel_log_finding;

#[path = "doctor_laravel.rs"]
mod laravel;
use laravel::laravel_checks;

use crate::core::text::msg;
use crate::sites::detect::{composer_php_constraint, constraint_min_series, series_at_least};
use crate::sites::envfile;
use crate::sites::fixes::writability;
use crate::sites::model::{effective_series, Site, SiteKind};

const RENEW_SOON_DAYS: i64 = 30;

fn php_version_finding(site: &Site, ctx: &DoctorCtx) -> Option<Finding> {
    let actual = effective_series(site, &ctx.php_installed, ctx.fallback_php.as_deref())?;
    let wanted = site.php.clone().unwrap_or_else(|| actual.clone());
    if wanted != actual {
        return Some(finding(
            Check::PhpVersion,
            Severity::Warn,
            msg!(
                "Sitenin PHP sürümü kurulu değil",
                "The PHP version of the site is not installed"
            ),
            msg!(
                "Site {wanted} için kuruldu; şu an {actual} kullanıyor.",
                "The site was set up for {wanted}; it uses {actual} right now."
            ),
        ));
    }
    let constraint = std::fs::read_to_string(site.path.join("composer.json"))
        .ok()
        .and_then(|text| composer_php_constraint(&text))?;
    let minimum = constraint_min_series(&constraint)?;
    (!series_at_least(&actual, &minimum)).then(|| {
        finding(
            Check::PhpVersion,
            Severity::Warn,
            msg!(
                "composer.json daha yeni bir PHP istiyor",
                "composer.json asks for a newer PHP"
            ),
            msg!(
                "composer.json en az PHP {minimum} istiyor ({constraint}); site {actual} \
                 kullanıyor.",
                "composer.json needs at least PHP {minimum} ({constraint}); the site uses \
                 {actual}."
            ),
        )
    })
}

fn certificate_finding(site: &Site, ctx: &DoctorCtx) -> Option<Finding> {
    if !site.ssl {
        return None;
    }
    match ctx.cert_days_left {
        None => Some(finding(
            Check::Certificate,
            Severity::Warn,
            msg!("Sertifika yok", "No certificate"),
            msg!(
                "Site HTTPS için işaretli ama sertifikası üretilemedi; şimdilik HTTP ile \
                 çalışıyor.",
                "The site is marked for HTTPS but its certificate could not be created; it runs \
                 over HTTP for now."
            ),
        )),
        Some(days) if days <= 0 => Some(finding(
            Check::Certificate,
            Severity::Error,
            msg!("Sertifikanın süresi dolmuş", "The certificate has expired"),
            msg!(
                "Sertifika artık geçersiz; SSL sayfasından hemen yenile.",
                "The certificate is no longer valid; renew it on the SSL page now."
            ),
        )),
        Some(days) if days < RENEW_SOON_DAYS => Some(finding(
            Check::Certificate,
            Severity::Info,
            msg!(
                "Sertifikanın süresi doluyor",
                "The certificate expires soon"
            ),
            msg!(
                "{days} gün kaldı; StackPort açılışta kendiliğinden yeniler.",
                "{days} days left; StackPort renews it by itself when it starts."
            ),
        )),
        Some(_) => None,
    }
}

pub fn run(site: &Site, ctx: &DoctorCtx) -> Vec<Finding> {
    let mut out: Vec<Finding> = Vec::new();
    if !site.path.is_dir() {
        out.push(finding(
            Check::Folder,
            Severity::Error,
            msg!("Site klasörü bulunamadı", "Site folder not found"),
            msg!(
                "{} artık yok ya da taşınmış.",
                "{} is gone or was moved.",
                site.path.display()
            ),
        ));
        return out;
    }
    let root = site.document_root();
    if !root.is_dir() {
        out.push(finding(
            Check::DocumentRoot,
            Severity::Error,
            msg!("Public klasörü bulunamadı", "Public folder not found"),
            msg!(
                "{} bulunamadı; site 404 döner.",
                "{} was not found; the site answers with 404.",
                root.display()
            ),
        ));
    }
    if site.kind == SiteKind::Laravel {
        laravel_checks(site, ctx, &mut out);
    }
    if let Some(f) = php_version_finding(site, ctx) {
        out.push(f);
    }
    if let Some(f) = certificate_finding(site, ctx) {
        out.push(f);
    }
    if site.kind == SiteKind::Laravel {
        if let Some(f) = laravel_log_finding(site) {
            out.push(f);
        }
    }
    if !out
        .iter()
        .any(|f| matches!(f.severity, Severity::Warn | Severity::Error))
    {
        out.insert(
            0,
            finding(
                Check::Overall,
                Severity::Ok,
                msg!("Site hazır", "The site is ready"),
                msg!(
                    "Kontrollerde sorun görünmüyor.",
                    "The checks found no problem."
                ),
            ),
        );
    }
    out
}

#[cfg(test)]
#[path = "doctor_checks_tests.rs"]
mod checks_tests;
#[cfg(test)]
#[path = "doctor_env_tests.rs"]
mod env_tests;
#[cfg(test)]
#[path = "doctor_report_tests.rs"]
mod report_tests;
/// Fix round 2's own additions (truncation rendering, `EnvInvalid`) kept their own file rather
/// than pushing the doctor's test file further over ~650 lines; that file has since been split
/// by topic into `doctor_{checks,env,report}_tests.rs` (CLAUDE.md §4.1).
#[cfg(test)]
#[path = "doctor_tests2.rs"]
mod tests2;
