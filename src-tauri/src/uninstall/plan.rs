//! Pure planner: facts + options in, the ordered step list out.
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::core::errors::{AppError, AppResult};
use crate::core::text::{msg, Text};

/// What the user has to type to delete their project folders as well. Deliberately the root
/// folder's own name rather than a sentence (controller ruling, 2026-09-17): the phrase
/// has to be identical in both UI languages, and typing the name of the thing being deleted is
/// the industry-standard confirmation. Compared case-**sensitively** after trimming, so a
/// distracted "stackport" does not count.
pub const CONFIRM_PHRASE: &str = "StackPort";

/// The declaration order is **not** the run order: [`plan`] decides that, and since review M5
/// it puts `RemoveRoot` *before* `RemoveAppSupport`/`RemoveAppLogs` so the root pointer outlives
/// a removal that failed. Nothing depends on the order of these variants (serde writes the
/// camelCase name), and `src/types/uninstall.ts` mirrors them as a union.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StepId {
    StopServices,
    RemoveResolvers,
    UntrustCa,
    RemoveFirefoxPolicy,
    DisableLoginItem,
    RemovePathBlock,
    RemoveAppSupport,
    RemoveAppLogs,
    RemoveRoot,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UninstallStep {
    pub id: StepId,
    pub title: Text,
    /// Exactly what this step will touch — paths, TLDs, service names.
    pub detail: Text,
    /// macOS will show a password dialog for this step.
    pub needs_admin: bool,
    /// Advisory, for the dialog and the checklist: a failure here is recorded and the uninstall
    /// carries on. `run_all` does **not** branch on it — it runs every step it is handed and
    /// stops for nothing. The one non-optional step ([`StepId::RemoveRoot`]) is the one the
    /// others are ordered around: the only thing that may cancel it is a stop sweep that did not
    /// finish (review m2, ruled advisory), and since review M5 the two steps that follow it —
    /// `RemoveAppSupport` and `RemoveAppLogs` — are skipped when it fails, so the root pointer
    /// outlives a removal that did not work.
    pub optional: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct UninstallOptions {
    /// Keep `www/` — the user's own projects. Default: yes.
    pub keep_www: bool,
    /// Must be [`CONFIRM_PHRASE`] when `keep_www` is false.
    pub confirmation: String,
}

impl Default for UninstallOptions {
    fn default() -> Self {
        Self {
            keep_www: true,
            confirmation: String::new(),
        }
    }
}

/// What the machine looks like right now. Gathered by the caller (Task 8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UninstallFacts {
    pub root: PathBuf,
    pub running_services: Vec<String>,
    /// TLDs whose `/etc/resolver/<tld>` file is provably StackPort's own.
    pub resolver_tlds: Vec<String>,
    pub ca_present: bool,
    pub firefox_policy: bool,
    pub login_item_enabled: bool,
    /// Shell startup files that currently hold StackPort's block.
    pub path_files: Vec<String>,
    pub app_support: PathBuf,
    pub app_logs: PathBuf,
    /// How many entries live under `www/` — shown so "her şeyi sil" is a conscious choice.
    pub www_entries: usize,
}

pub fn validate_options(options: &UninstallOptions) -> AppResult<()> {
    if options.keep_www || options.confirmation.trim() == CONFIRM_PHRASE {
        return Ok(());
    }
    Err(AppError::invalid(msg!(
        "Projeleri de silmek için kutuya {CONFIRM_PHRASE} yaz",
        "To delete the projects too, type {CONFIRM_PHRASE} in the box"
    ))
    .hint(msg!(
        "Yazmazsan www klasörü olduğu gibi kalır",
        "Otherwise the www folder stays as it is"
    )))
}

fn step(id: StepId, title: Text, detail: Text, needs_admin: bool, optional: bool) -> UninstallStep {
    UninstallStep {
        id,
        title,
        detail,
        needs_admin,
        optional,
    }
}

/// Always planned, whatever the snapshot says (review I3). The confirm dialog is read *before*
/// anything happens, and boot, a finishing install job or the Services page can bring a daemon
/// up inside that window; a plan without this step would then unlink binaries, sockets, pidfiles
/// and MySQL data underneath a live process. `run_all` runs it first even if a caller's list
/// omits it.
pub fn stop_services_step(running: &[String]) -> UninstallStep {
    step(
        StepId::StopServices,
        msg!("Servisleri durdur", "Stop the services"),
        match running.is_empty() {
            true => msg!("çalışan servis yok", "no service is running"),
            false => running.join(", ").into(),
        },
        false,
        true,
    )
}

pub fn plan(facts: &UninstallFacts, options: &UninstallOptions) -> Vec<UninstallStep> {
    let mut steps = vec![stop_services_step(&facts.running_services)];
    if !facts.resolver_tlds.is_empty() {
        steps.push(step(
            StepId::RemoveResolvers,
            msg!("Çözümleyici dosyalarını sil", "Delete the resolver files"),
            facts
                .resolver_tlds
                .iter()
                .map(|tld| format!("/etc/resolver/{tld}"))
                .collect::<Vec<_>>()
                .join(", ")
                .into(),
            true,
            true,
        ));
    }
    if facts.ca_present {
        steps.push(step(
            StepId::UntrustCa,
            msg!("CA güvenini kaldır", "Remove the CA trust"),
            msg!(
                "Anahtar zincirindeki StackPort Local CA silinir (macOS şifreni sorabilir)",
                "StackPort Local CA is deleted from the keychain (macOS may ask for your password)"
            ),
            false,
            true,
        ));
    }
    if facts.firefox_policy {
        steps.push(step(
            StepId::RemoveFirefoxPolicy,
            msg!("Firefox ayarını geri al", "Undo the Firefox setting"),
            msg!(
                "org.mozilla.firefox policy'sinden StackPort CA'sı çıkarılır",
                "The StackPort CA is taken out of the org.mozilla.firefox policy"
            ),
            false,
            true,
        ));
    }
    if facts.login_item_enabled {
        steps.push(step(
            StepId::DisableLoginItem,
            msg!(
                "Oturum açılışında başlatmayı kapat",
                "Turn off starting at login"
            ),
            msg!(
                "LaunchAgent kaydı silinir",
                "The LaunchAgent entry is deleted"
            ),
            false,
            true,
        ));
    }
    if !facts.path_files.is_empty() {
        steps.push(step(
            StepId::RemovePathBlock,
            msg!(
                "Terminal PATH bloğunu sil",
                "Delete the terminal PATH block"
            ),
            facts.path_files.join(", ").into(),
            false,
            true,
        ));
    }
    // Every site-owned file lives inside the root — `config/sites.json`, the per-site vhosts and
    // their `custom/` folders, the per-site nginx logs, the per-site certificates and both
    // backup trees (`backups/config/` and the `.env` copies in `backups/env/<id>/`). So there is
    // no per-site step and there must not be one: this single step takes them all. The one
    // site-owned thing outside the root is the user's own project folder, which is never deleted
    // by path — a project inside `www/` survives through `keep_www`, one outside by construction.
    let detail = match options.keep_www {
        true => msg!(
            "{} — sertifikalar, vhost'lar, veritabanları ve .env yedekleri dahil her şey silinir; \
             www klasörü korunur",
            "{}: everything is deleted, including certificates, vhosts, databases and .env \
             backups; the www folder is kept",
            facts.root.display()
        ),
        false => msg!(
            "{} — sertifikalar, vhost'lar, veritabanları ve .env yedekleri dahil her şey, www \
             içindeki {} proje dahil silinir",
            "{}: everything is deleted, including certificates, vhosts, databases, .env backups \
             and the projects in www ({})",
            facts.root.display(),
            facts.www_entries
        ),
    };
    steps.push(step(
        StepId::RemoveRoot,
        msg!("StackPort klasörünü sil", "Delete the StackPort folder"),
        detail,
        false,
        false,
    ));
    // **After** the root, not before it (review M5). `RemoveAppSupport` deletes `app.json`, the
    // pointer that tells StackPort where its root is: removed first, a `RemoveRoot` that failed
    // would leave a full root the app can no longer find — `bootstrap_runtime` answers `None`,
    // every command answers `not_configured`, and there is no way to plan the uninstall again.
    // The executor skips both when `RemoveRoot` failed, so the pointer really does outlive it.
    steps.push(step(
        StepId::RemoveAppSupport,
        msg!(
            "Uygulama ayar dosyasını sil",
            "Delete the app's settings file"
        ),
        facts.app_support.display().to_string().into(),
        false,
        true,
    ));
    steps.push(step(
        StepId::RemoveAppLogs,
        msg!("Uygulama loglarını sil", "Delete the app's logs"),
        facts.app_logs.display().to_string().into(),
        false,
        true,
    ));
    steps
}

/// The part of [`plausible_root`] that needs no `home`: absolute and at least
/// `/<something>/<root>` deep, so `/`, `/Users`, `/Applications`, `/tmp` and any relative path
/// are refused outright.
fn deep_enough(root: &Path) -> bool {
    root.is_absolute() && root.components().count() >= 3
}

/// Is this path shaped like a StackPort root at all? Purely lexical — no filesystem access and
/// no `$HOME` read, which is why `home` is a **parameter**: the executor clones it out of
/// `UninstallCtx`, and a test must never be able to reach the real home through this.
///
/// It refuses anything that is not absolute, anything shallower than `/<dir>/<root>`, the home
/// directory itself, and every ancestor of home. That last pair is not a corrupted-`app.json`
/// guard: `commands::setup::validate_root` accepts `$HOME`, `/Users/Shared` and `~/Documents`,
/// so the wizard's own folder picker reaches them (review R1). What it cannot see is a
/// differently-spelled home (`/System/Volumes/Data/Users/x`, a symlinked home) — the executor
/// closes that with an inode comparison, and the StackPort-layout check vets the rest.
pub fn plausible_root(root: &Path, home: &Path) -> bool {
    deep_enough(root) && root != home && !home.starts_with(root)
}

/// Everything directly under `root`, minus `www` when it is being kept. Sorted, so the order a
/// test sees is the order the executor uses. A root that is not even [`deep_enough`] yields
/// nothing at all; the rest of the guards live in `remove_root_in`, which runs them **before**
/// calling this and reports each refusal as a failed step rather than deleting.
pub fn root_entries_to_remove(root: &Path, keep_www: bool) -> Vec<PathBuf> {
    if !deep_enough(root) {
        log::error!("uninstall: refusing to enumerate {}", root.display());
        return Vec::new();
    }
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut out: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        // Case-insensitively: APFS is case-insensitive by default, `paths.www()` would still
        // open a directory created as `WWW`, and a byte-for-byte filter would delete it.
        .filter(|p| {
            !(keep_www
                && p.file_name()
                    .map(|n| n.eq_ignore_ascii_case("www"))
                    .unwrap_or(false))
        })
        .collect();
    out.sort();
    out
}

#[cfg(test)]
#[path = "plan_tests.rs"]
mod tests;
