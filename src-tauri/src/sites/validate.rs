//! Domain and PHP rules for a site form, the id/slug derivation (spec §4.10, §6) and the
//! re-validation every row of `sites.json` goes through on load. The folder rules live next
//! door in [`crate::sites::pathrules`] and are re-exported here, so callers see one module.
use crate::core::config::{valid_size, AppConfig};
use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::paths::Paths;
use crate::core::text::{msg, Pair, Text};
use crate::dns::resolver::valid_hostname;
use crate::sites::model::{Site, SiteForm, SiteKind};

pub use crate::sites::naming::{
    allowed_tlds, normalize_host, reserved_hostnames, site_id, slug, tld_of, unique_domain,
    BUILTIN_TLD,
};
pub use crate::sites::pathrules::{
    canonical_site_path, check_stored_path, has_nginx_unsafe_char, valid_public_path,
    NGINX_UNSAFE_HINT,
};

#[path = "validate_stored.rs"]
mod stored;
pub use stored::validate_stored;

const MAX_NAME: usize = 80;
const MAX_ALIASES: usize = 10;
const TLD_HINT: Pair = Pair(
    "Bu uzantı listede yok — önce DNS sayfasından ekle",
    "This suffix is not in the list; add it on the DNS page first",
);

/// Everything `validate_form` needs besides the form itself.
pub struct FormContext<'a> {
    pub paths: &'a Paths,
    pub config: &'a AppConfig,
    /// Installed PHP series, newest first (`services::configure::installed_php_series`).
    pub installed_php: &'a [String],
    pub existing: &'a [Site],
    /// `Some(id)` when an existing site is being edited: its own names are not duplicates and
    /// its `id`/`created_at` are preserved.
    pub editing: Option<&'a str>,
}

fn check_host(host: &str, allowed: &[String], reserved: &[String], what: Text) -> AppResult<()> {
    if !valid_hostname(host) {
        return Err(
            AppError::invalid(msg!("Geçersiz {what}: {host}", "Invalid {what}: {host}")).hint(
                msg!(
                    "Küçük harf, rakam, tire ve nokta kullan",
                    "Use lower-case letters, digits, hyphens and dots"
                ),
            ),
        );
    }
    if reserved.iter().any(|r| r == host) {
        return Err(AppError::invalid(msg!(
            "Bu ad StackPort tarafından kullanılıyor: {host}",
            "StackPort uses this name itself: {host}"
        )));
    }
    if tld_of(host, allowed).is_none() {
        return Err(
            AppError::invalid(msg!("Bilinmeyen uzantı: {host}", "Unknown suffix: {host}"))
                .hint(TLD_HINT),
        );
    }
    Ok(())
}

pub fn validate_form(ctx: &FormContext, form: &SiteForm) -> AppResult<Site> {
    let allowed = allowed_tlds(ctx.config);
    let reserved = reserved_hostnames(ctx.config);

    let domain = normalize_host(&form.domain);
    check_host(&domain, &allowed, &reserved, msg!("alan adı", "domain"))?;

    let mut aliases: Vec<String> = Vec::new();
    for raw in &form.aliases {
        let alias = normalize_host(raw);
        if alias.is_empty() {
            continue;
        }
        check_host(&alias, &allowed, &reserved, "alias".into())?;
        if alias == domain {
            return Err(AppError::invalid(msg!(
                "Alias, sitenin kendi alan adıyla aynı olamaz",
                "An alias cannot be the site's own domain"
            )));
        }
        if !aliases.contains(&alias) {
            aliases.push(alias);
        }
    }
    if aliases.len() > MAX_ALIASES {
        return Err(AppError::invalid(msg!(
            "En fazla {MAX_ALIASES} alias eklenebilir",
            "At most {MAX_ALIASES} aliases can be added"
        )));
    }

    let mine: Vec<&str> = std::iter::once(domain.as_str())
        .chain(aliases.iter().map(String::as_str))
        .collect();
    for other in ctx.existing {
        if ctx.editing == Some(other.id.as_str()) {
            continue;
        }
        for used in std::iter::once(&other.domain).chain(other.aliases.iter()) {
            if mine.contains(&used.as_str()) {
                return Err(AppError::new(
                    ErrorKind::Conflict,
                    msg!(
                        "Bu alan adı zaten kullanılıyor: {used}",
                        "This domain is already in use: {used}"
                    ),
                )
                .hint(msg!(
                    "{} sitesi bu adı kullanıyor",
                    "The site {} uses this name",
                    other.name
                )));
            }
        }
    }

    let path = canonical_site_path(ctx.paths, &form.path)?;

    let public_path = form.public_path.trim().trim_matches('/').to_string();
    if !valid_public_path(&public_path) {
        return Err(AppError::invalid(msg!(
            "Public klasörü göreli olmalı ve .. içeremez",
            "The public folder must be relative and cannot contain .."
        ))
        .hint(msg!("Örnek: public", "Example: public")));
    }
    if has_nginx_unsafe_char(&public_path) {
        return Err(AppError::invalid(msg!(
            "Public klasörü nginx'in kabul etmediği bir karakter içeriyor",
            "The public folder has a character nginx does not accept"
        ))
        .hint(NGINX_UNSAFE_HINT));
    }

    let php = match form.kind {
        SiteKind::Static => None,
        _ => {
            let series = form
                .php
                .as_ref()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    AppError::new(
                        ErrorKind::NotInstalled,
                        msg!(
                            "Site için bir PHP sürümü seç",
                            "Pick a PHP version for the site"
                        ),
                    )
                    .hint(msg!(
                        "Servisler ekranından bir PHP sürümü kur",
                        "Install a PHP version on the Services page"
                    ))
                })?;
            if !ctx.installed_php.iter().any(|s| s == &series) {
                return Err(AppError::new(
                    ErrorKind::NotInstalled,
                    msg!("PHP {series} kurulu değil", "PHP {series} is not installed"),
                )
                .hint(msg!(
                    "Servisler ekranından bu sürümü kur ya da başka bir sürüm seç",
                    "Install this version on the Services page or pick another one"
                )));
            }
            Some(series)
        }
    };

    if !valid_size(&form.max_body_size) {
        return Err(AppError::invalid(msg!(
            "Yükleme boyutu geçersiz",
            "The upload size is not valid"
        ))
        .hint(msg!("Örnek: 256m, 1g, 512k", "Example: 256m, 1g, 512k")));
    }

    let name = {
        let trimmed = form.name.trim();
        if trimmed.is_empty() {
            domain.clone()
        } else {
            trimmed.to_string()
        }
    };
    if name.chars().count() > MAX_NAME {
        return Err(AppError::invalid(msg!(
            "Site adı en fazla {MAX_NAME} karakter olabilir",
            "The site name can be at most {MAX_NAME} characters"
        )));
    }

    let previous = ctx
        .editing
        .and_then(|id| ctx.existing.iter().find(|s| s.id == id));
    let (id, created_at) = match previous {
        Some(site) => (site.id.clone(), site.created_at.clone()),
        None => {
            let taken: Vec<String> = ctx.existing.iter().map(|s| s.id.clone()).collect();
            // UTC with a `Z`, the shape spec §5.3 records and `SiteCert.not_after` already
            // uses — `createdAt` is stored, never displayed, so a local offset only made the
            // file inconsistent with every other timestamp StackPort writes.
            (
                site_id(&domain, &allowed, &taken),
                chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            )
        }
    };

    Ok(Site {
        id,
        name,
        domain,
        aliases,
        path,
        public_path,
        kind: form.kind,
        php,
        ssl: form.ssl,
        // A site without a certificate cannot redirect to HTTPS, so the stored flag follows
        // the SSL switch rather than contradicting it.
        force_https: form.ssl && form.force_https,
        max_body_size: form.max_body_size.trim().to_string(),
        created_at,
    })
}

#[cfg(test)]
#[path = "validate_tests.rs"]
mod tests;
