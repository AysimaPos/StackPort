//! The doctor's wire types (spec §3.5) and the small pure helpers built directly on them: what a
//! `Finding` looks like, the context the checks need, and the desired `.env` pairs those checks
//! diff against. Split out of `doctor.rs` to keep that file under the project's ~300-line
//! guideline; `doctor.rs` re-exports everything here with `pub use types::*`, so every existing
//! `sites::doctor::{Check, Finding, DoctorCtx, MysqlFacts, Severity, desired_env, ...}` path
//! keeps resolving.
use serde::{Deserialize, Serialize};

use crate::core::text::{msg, Text};
use crate::sites::envfile;
use crate::sites::fixes::{chown_command, PermissionReport};
use crate::sites::model::Site;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Severity {
    Ok,
    Info,
    Warn,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Check {
    Overall,
    Folder,
    DocumentRoot,
    Env,
    /// `.env` exists but could not be read (foreign-owned, a directory, non-UTF-8, too large…).
    /// Distinct from `Env` (which means the file is not there at all): offering the "copy from
    /// `.env.example`" fix here would dead-end on `envfile::copy_example`'s own "already exists"
    /// guard, and every check that needs the file's content is skipped rather than guessed at.
    EnvUnreadable,
    /// `.env` is readable text but has a line Laravel's own loader would refuse (an unterminated
    /// quote, a bare unquoted space…) — `envfile::unloadable_lines` found something. Distinct
    /// from `EnvUnreadable`: the bytes are fine, the *syntax* is not. Nothing here is fixable
    /// automatically (StackPort would have to guess the user's intent), and every check that
    /// needs the file's content is skipped, exactly as for `EnvUnreadable`.
    EnvInvalid,
    AppKey,
    Vendor,
    Permissions,
    AppUrl,
    Database,
    DatabaseMissing,
    PhpVersion,
    Certificate,
    LaravelLog,
}

impl Check {
    /// Whether `sites_doctor_fix` knows how to repair this check at all. A finding's own
    /// `fixable` flag is narrower: it also requires the tool the fix needs to be installed.
    pub fn is_fixable(self) -> bool {
        matches!(
            self,
            Check::Env
                | Check::AppKey
                | Check::Vendor
                | Check::Permissions
                | Check::AppUrl
                | Check::Database
                | Check::DatabaseMissing
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Finding {
    pub check: Check,
    pub severity: Severity,
    pub title: Text,
    pub detail: Text,
    pub fixable: bool,
    /// A command the user has to run themselves; StackPort never executes it.
    pub command: Option<String>,
}

/// What the doctor knows about StackPort's MySQL. `databases` is `Some` only when the server
/// actually answered — a failed listing must not be read as "the database is missing". `Debug`
/// is hand-written (rather than derived) so a stray `log::debug!("{facts:?}")` upstream can
/// never print the root password.
#[derive(Clone, PartialEq, Eq)]
pub struct MysqlFacts {
    pub port: u16,
    pub password: String,
    pub running: bool,
    pub databases: Option<Vec<String>>,
}

impl std::fmt::Debug for MysqlFacts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MysqlFacts")
            .field("port", &self.port)
            .field("password", &"<redacted>")
            .field("running", &self.running)
            .field("databases", &self.databases)
            .finish()
    }
}

/// Everything the doctor cannot read from the project folder itself. `Debug` is hand-written for
/// the same reason as [`MysqlFacts`] — `mysql` carries the same password.
#[derive(Clone, PartialEq, Eq)]
pub struct DoctorCtx {
    pub site_url: String,
    /// `None` when MySQL is not installed: no database check is made at all then.
    pub mysql: Option<MysqlFacts>,
    /// Installed PHP series, newest first.
    pub php_installed: Vec<String>,
    pub fallback_php: Option<String>,
    pub composer_installed: bool,
    /// Days left on the site's certificate; `None` when there is none.
    pub cert_days_left: Option<i64>,
}

impl std::fmt::Debug for DoctorCtx {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DoctorCtx")
            .field("site_url", &self.site_url)
            .field("mysql", &self.mysql)
            .field("php_installed", &self.php_installed)
            .field("fallback_php", &self.fallback_php)
            .field("composer_installed", &self.composer_installed)
            .field("cert_days_left", &self.cert_days_left)
            .finish()
    }
}

pub fn finding(
    check: Check,
    severity: Severity,
    title: impl Into<Text>,
    detail: impl Into<Text>,
) -> Finding {
    Finding {
        check,
        severity,
        title: title.into(),
        detail: detail.into(),
        fixable: false,
        command: None,
    }
}

pub fn fixable(
    check: Check,
    severity: Severity,
    title: impl Into<Text>,
    detail: impl Into<Text>,
    can: bool,
) -> Finding {
    Finding {
        fixable: can,
        ..finding(check, severity, title, detail)
    }
}

/// The database name this site uses: `DB_DATABASE` when it has one, else the site's id.
pub fn effective_database(site: &Site, env_text: &str) -> String {
    envfile::get(env_text, "DB_DATABASE")
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| site.id.clone())
}

pub fn desired_app_url(ctx: &DoctorCtx) -> Vec<(String, String)> {
    vec![("APP_URL".to_string(), ctx.site_url.clone())]
}

/// StackPort's own MySQL coordinates. `DB_DATABASE` is only proposed when the project does not
/// name one yet — an existing name points at the user's data and is never rewritten.
pub fn desired_database(site: &Site, ctx: &DoctorCtx, env_text: &str) -> Vec<(String, String)> {
    let Some(mysql) = ctx.mysql.as_ref() else {
        return Vec::new();
    };
    let mut pairs = vec![
        ("DB_CONNECTION".to_string(), "mysql".to_string()),
        ("DB_HOST".to_string(), "127.0.0.1".to_string()),
        ("DB_PORT".to_string(), mysql.port.to_string()),
        ("DB_USERNAME".to_string(), "root".to_string()),
        ("DB_PASSWORD".to_string(), mysql.password.clone()),
    ];
    if envfile::get(env_text, "DB_DATABASE")
        .filter(|v| !v.trim().is_empty())
        .is_none()
    {
        pairs.push(("DB_DATABASE".to_string(), site.id.clone()));
    }
    pairs
}

pub fn desired_env(site: &Site, ctx: &DoctorCtx, env_text: &str) -> Vec<(String, String)> {
    let mut pairs = desired_app_url(ctx);
    pairs.extend(desired_database(site, ctx, env_text));
    pairs
}

/// Rendered from a [`PermissionReport`]; `None` when there is nothing to say. A symlinked root
/// and a truncated walk are reported like a foreign owner — something only the user, not a
/// chmod pass, can resolve — because StackPort did not actually examine everything.
pub fn permission_finding(site: &Site, report: &PermissionReport) -> Option<Finding> {
    if report.is_ok() {
        return None;
    }
    if !report.symlinked.is_empty() {
        let list = report
            .symlinked
            .iter()
            .map(|p| p.display().to_string())
            .collect::<Vec<_>>()
            .join(", ");
        return Some(finding(
            Check::Permissions,
            Severity::Warn,
            msg!(
                "storage bir sembolik bağlantı",
                "storage is a symbolic link"
            ),
            msg!(
                "StackPort bağın gösterdiği klasöre dokunmaz: {list}. Bağlantıyı kaldırıp gerçek \
                 bir klasör koy ya da izinleri elle düzenle.",
                "StackPort does not touch the folder the link points to: {list}. Replace the link \
                 with a real folder or fix the permissions by hand."
            ),
        ));
    }
    if !report.foreign.is_empty() {
        let list = report
            .foreign
            .iter()
            .map(|p| p.display().to_string())
            .collect::<Vec<_>>()
            .join(", ");
        return Some(Finding {
            command: Some(chown_command(&site.path)),
            ..finding(
                Check::Permissions,
                Severity::Warn,
                msg!(
                    "storage ve bootstrap/cache başka bir kullanıcıya ait",
                    "storage and bootstrap/cache belong to another user"
                ),
                msg!(
                    "{} dosya başka bir kullanıcıya ait: {list}. StackPort yönetici yetkisi \
                     kullanmaz; aşağıdaki komutu kendi terminalinde çalıştır.",
                    "Files that belong to another user: {} ({list}). StackPort does not use \
                     administrator rights; run the command below in your own terminal.",
                    report.foreign_total
                ),
            )
        });
    }
    let mut parts: Vec<Text> = Vec::new();
    if !report.missing.is_empty() {
        parts.push(msg!(
            "{} klasör eksik",
            "Missing folders: {}",
            report.missing_total
        ));
    }
    if !report.not_writable.is_empty() {
        parts.push(msg!(
            "{} dosya yazılamıyor",
            "Files not writable: {}",
            report.not_writable_total
        ));
    }
    if parts.is_empty() {
        // The only reason `is_ok()` is false is `truncated` (symlinked/foreign were already
        // handled above): nothing is actually broken in what was examined, so this must never
        // render as the "yazılamıyor" Error — that would be a permanently red, unfixable finding
        // over a perfectly healthy tree that merely outgrew the budget.
        return Some(finding(
            Check::Permissions,
            Severity::Warn,
            msg!(
                "storage çok büyük; tamamı denetlenmedi",
                "storage is very large; not all of it was checked"
            ),
            msg!(
                "İlk {} öğe denetlendi ve sorun bulunmadı. Gerisi denetlenmedi — önbelleği \
                 temizlemek için: php artisan cache:clear",
                "The first {} items were checked and no problem was found. The rest was not \
                 checked. To clear the cache: php artisan cache:clear",
                report.checked
            ),
        ));
    }
    let mut detail = msg!(
        "{}. Düzelt: eksik klasörler oluşturulur ve chmod -R u+rwX uygulanır.",
        "{}. The fix creates the missing folders and runs chmod -R u+rwX.",
        Text::join(&parts, ", ")
    );
    if report.truncated {
        detail = msg!(
            "{detail} İlk {} öğe denetlendi; gerisi denetlenmedi.",
            "{detail} The first {} items were checked; the rest was not.",
            report.checked
        );
    }
    Some(fixable(
        Check::Permissions,
        Severity::Error,
        msg!(
            "storage ve bootstrap/cache yazılamıyor",
            "storage and bootstrap/cache are not writable"
        ),
        detail,
        true,
    ))
}
