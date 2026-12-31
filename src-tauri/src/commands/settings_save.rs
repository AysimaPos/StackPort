//! Merging, validating and saving `stackport.json`, plus the PATH-block toggle.
//!
//! Split out of [`super`] so both files stay under the size limit (CLAUDE.md §4.1) and
//! re-exported by it: `commands::settings::update_blocking` stays the path callers and tests
//! use. Nothing here touches the `AppState` — everything arrives as a parameter, so every rule
//! below is testable against a temp root and a temp HOME.
use std::path::Path;

use serde_json::Value;

use crate::core::config::{AppConfig, ConfigStore, StepState};
use crate::core::errors::{AppError, AppResult};
use crate::core::state::RuntimeCtx;
use crate::core::text::msg;

/// macOS refuses a loopback bind below 1024 to a non-root process (CLAUDE.md §8), and StackPort
/// never runs as root — so a DNS port under this could only ever fail with EACCES.
const MIN_DNS_PORT: u16 = 1024;

/// RFC 7386 merge patch: objects merge key by key, arrays replace whole, and a **`null`
/// removes** the key instead of assigning null to it.
///
/// The removal is what makes a deep-partial `ConfigPatch` work from the frontend:
/// `JSON.stringify` drops an optional field that was never set, but an optional the user
/// *cleared* goes over the wire as `null` — and assigning that null made `serde` fail the whole
/// save with a type mismatch ("Ayarlar geçersiz") over one field. Removed, the key falls back to
/// its `#[serde(default)]`, which is exactly what "cleared" means for `AppConfig`. A `null` for
/// a key that is not there changes nothing.
pub fn merge_patch(mut base: Value, patch: &Value) -> Value {
    if let (Some(base_obj), Some(patch_obj)) = (base.as_object_mut(), patch.as_object()) {
        for (key, value) in patch_obj {
            if value.is_null() {
                base_obj.remove(key);
                continue;
            }
            let nested =
                value.is_object() && base_obj.get(key).map(Value::is_object).unwrap_or(false);
            if nested {
                let current = base_obj.remove(key).unwrap_or(Value::Null);
                base_obj.insert(key.clone(), merge_patch(current, value));
            } else {
                base_obj.insert(key.clone(), value.clone());
            }
        }
    }
    base
}

pub fn validate_config(c: &AppConfig) -> AppResult<()> {
    let ports = [c.ports.http, c.ports.https, c.ports.mysql, c.ports.dns];
    if ports.contains(&0) {
        return Err(AppError::invalid(msg!(
            "Port 0 olamaz",
            "A port cannot be 0"
        )));
    }
    // Before the duplicate rule (Plan 04 backlog): `ports.dns = 80` collides *and* needs root,
    // and "DNS portu 1024'ten küçük olamaz" is the half the user can act on.
    // nginx keeps the wildcard `listen 80;` form, which a user *can* bind on macOS; a loopback
    // bind cannot, and the DNS server is loopback-only by design.
    if c.ports.dns < MIN_DNS_PORT {
        return Err(AppError::invalid(msg!(
            "DNS portu 1024'ten küçük olamaz",
            "The DNS port cannot be below 1024"
        ))
        .hint(msg!(
            "35353 gibi yüksek bir port seç",
            "Pick a high port such as 35353"
        )));
    }
    let mut sorted = ports.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    if sorted.len() != ports.len() {
        return Err(AppError::invalid(msg!(
            "Portlar birbirinden farklı olmalı",
            "The ports must differ from each other"
        )));
    }
    if let Some(bad) = c.tlds.iter().find(|t| !crate::dns::resolver::valid_tld(t)) {
        return Err(
            AppError::invalid(msg!("Geçersiz TLD: {bad}", "Invalid TLD: {bad}")).hint(msg!(
                "Küçük harf, rakam ve tire kullan; 'local' mDNS için ayrılmıştır",
                "Use lower-case letters, digits and hyphens; 'local' is reserved for mDNS"
            )),
        );
    }
    if !matches!(c.language.as_str(), "tr" | "en") {
        return Err(AppError::invalid(msg!(
            "Desteklenmeyen dil",
            "Unsupported language"
        )));
    }
    c.nginx.validate()?;
    Ok(())
}

/// Controller rulings Q7 and I1: the TLD list has exactly one door, the DNS page. Only
/// `dns_add_tld` / `dns_remove_tld` also install and remove the `/etc/resolver/<tld>` file that
/// makes a suffix resolve at all, so a TLD added through an arbitrary settings patch would get a
/// certificate and a vhost and still answer nothing — with no message anywhere, and a TLD removed
/// through one would leave a site without the name it answers on.
///
/// It is enforced at the **lowest** level every settings save goes through ([`update_blocking`]),
/// not at the command, so no caller can reach the old path. That is also why there is no
/// "a site still uses this suffix" guard here any more: with `tlds` refused outright, a settings
/// patch can never remove one, and the rule that protects a site lives where it can still fire —
/// `commands::dns::guard_tld_removal`, reached from `dns_remove_tld`.
pub(crate) fn guard_tld_patch(patch: &Value) -> AppResult<()> {
    match patch.pointer("/tlds").is_some() {
        true => Err(AppError::invalid(msg!(
            "TLD listesi DNS sayfasından yönetilir",
            "The TLD list is managed on the DNS page"
        ))
        .hint(msg!(
            "Uzantıları DNS sayfasından ekle ya da kaldır",
            "Add or remove suffixes on the DNS page"
        ))),
        false => Ok(()),
    }
}

/// An object-typed field of `AppConfig` — `ports`, `mysql`, `nginx`, `ssl`, `setup`,
/// `restartPolicy`, `services` — may only ever be patched with an object.
///
/// This is the door [`merge_patch`]'s RFC 7386 removal needs (review fix round 1, I3). A patch
/// of `{"mysql": null}` drops the whole group, `AppConfig`'s container-level `#[serde(default)]`
/// rebuilds it, and `root_password` quietly becomes `""` while the real server still wants the
/// old one — right past the `/mysql/rootPassword` guard below, which only looks at the leaf.
/// The same shape resets `ports` (nginx back to 80/443), `setup` (the wizard re-opens) and
/// `nginx`. Before the removal existed this shape failed deserialization, which is why nothing
/// needed to say so.
///
/// The group list comes from `AppConfig::default()` itself rather than from a list kept by hand
/// here, so a group added later is covered without anybody remembering this function.
pub(crate) fn guard_object_groups(patch: &Value) -> AppResult<()> {
    let Some(patch_obj) = patch.as_object() else {
        return Ok(());
    };
    let shape = serde_json::to_value(AppConfig::default())?;
    let is_group = |key: &str| shape.get(key).map(Value::is_object).unwrap_or(false);
    match patch_obj
        .iter()
        .find(|(key, value)| is_group(key) && !value.is_object())
    {
        Some((key, _)) => Err(AppError::invalid(msg!(
            "Ayar grupları silinemez",
            "Setting groups cannot be deleted"
        ))
        .hint(msg!(
            "Grubun içindeki alanları tek tek değiştir",
            "Change the fields inside the group one by one"
        ))
        .details(format!("patch set the object group {key} to a non-object"))),
        None => Ok(()),
    }
}

/// Merge → validate, without saving anything: what `settings_preview` plans against and what
/// [`update_blocking`] assigns once the store's write lock is held.
///
/// The MySQL root password is refused here, before anything is merged (Plan 03 backlog): it is
/// never handed out and never taken back, so the only door to it is the MySQL page.
pub(crate) fn merged_config(before: &AppConfig, patch: &Value) -> AppResult<AppConfig> {
    // Before the leaf guard below, because deleting the group is how you would get past it.
    guard_object_groups(patch)?;
    if patch.pointer("/mysql/rootPassword").is_some() {
        return Err(AppError::invalid(msg!(
            "MySQL root şifresi buradan değiştirilemez",
            "The MySQL root password cannot be changed here"
        ))
        .hint(msg!(
            "MySQL sayfasından değiştir",
            "Change it on the MySQL page"
        )));
    }
    let merged = merge_patch(serde_json::to_value(before)?, patch);
    let next: AppConfig = serde_json::from_value(merged).map_err(|e| {
        AppError::invalid(msg!("Ayarlar geçersiz", "The settings are not valid"))
            .details(e.to_string())
    })?;
    validate_config(&next)?;
    Ok(next)
}

/// Only `tlds` and `ports` are rendered into something outside `stackport.json`: nginx's
/// `listen` lines, phpMyAdmin's `server_name` and the `_default` certificate's SANs. Everything
/// else a patch may touch is read from the config wherever it is used, so it costs no render.
pub(crate) fn needs_reconfigure(before: &AppConfig, after: &AppConfig) -> bool {
    before.tlds != after.tlds || before.ports != after.ports
}

/// Reads, merges, validates and assigns under the store's write lock: a concurrent update
/// between the read and the write can no longer be overwritten, and a patch that fails
/// validation leaves the file and the in-memory config untouched. Also reports whether what
/// changed needs [`crate::services::configure::configure_all`] run over it.
pub(crate) fn update_blocking(config: &ConfigStore, patch: &Value) -> AppResult<(AppConfig, bool)> {
    // First, and before the store's write lock is even taken: a `tlds` patch is refused outright
    // (ruling I1), so nothing is merged, nothing is saved and no backup is rotated for it.
    guard_tld_patch(patch)?;
    let before = config.get();
    let saved = config.try_update(|c| {
        *c = merged_config(c, patch)?;
        Ok(())
    })?;
    let reconfigure = needs_reconfigure(&before, &saved);
    Ok((saved, reconfigure))
}

/// Reopens the wizard and changes nothing else: every finished step keeps its `Done`, so a
/// second run of the setup only has to redo what was never done. One `ConfigStore::update` —
/// no `configure_all`, no re-render, no `sites_ops`.
pub(crate) fn rerun_setup_blocking(rt: &RuntimeCtx) -> AppResult<()> {
    rt.config.update(|c| c.setup.completed = false).map(|_| ())
}

/// Writes or removes the marked PATH block in the user's shell startup files and records the
/// choice. An explicit choice — either way — also finishes the wizard's PATH step. A shell file
/// whose block is broken is reported (`ConfigInvalid`) and nothing is written or flipped.
pub(crate) fn set_path_integration_blocking(
    rt: &RuntimeCtx,
    home: &Path,
    enabled: bool,
) -> AppResult<()> {
    let backups = rt.paths.shell_backups();
    match enabled {
        true => crate::shell::path::enable(home, rt.paths.root(), &backups)?,
        false => crate::shell::path::disable(home, rt.paths.root(), &backups)?,
    };
    rt.config.update(|c| {
        c.path_integration = enabled;
        c.setup.path = StepState::Done;
    })?;
    Ok(())
}
