//! The checks only a Laravel project gets. Split out of [`super`] (CLAUDE.md §4.1).
use super::*;

/// `env_text` is `None` when `.env` is missing, could not be read, or reads but has a line
/// Laravel's own loader would refuse — the three are reported as different checks (`Env` /
/// `EnvUnreadable` / `EnvInvalid`) below, and every check that needs the file's content is
/// skipped in all three cases rather than guessed at.
pub(super) fn laravel_checks(site: &Site, ctx: &DoctorCtx, out: &mut Vec<Finding>) {
    let env_path = envfile::env_path(&site.path);
    let env_missing = matches!(
        std::fs::symlink_metadata(&env_path),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound
    );
    let env_raw: Option<String> = if env_missing {
        None
    } else {
        envfile::read(&site.path).ok()
    };
    let invalid_lines = env_raw
        .as_deref()
        .map(envfile::unloadable_lines)
        .unwrap_or_default();
    // Readable bytes, but not something Laravel's own loader would accept — content checks
    // below must not trust it, same as a missing or unreadable file.
    let env_text: Option<&str> = env_raw.as_deref().filter(|_| invalid_lines.is_empty());

    if env_missing {
        let has_example = site.path.join(envfile::ENV_EXAMPLE).is_file();
        out.push(fixable(
            Check::Env,
            Severity::Error,
            msg!(".env dosyası yok", "No .env file"),
            if has_example {
                msg!(
                    ".env.example dosyasından kopyalanabilir.",
                    "It can be copied from .env.example."
                )
            } else {
                msg!(
                    "Projede .env de .env.example de yok; dosyayı elle oluşturman gerekiyor.",
                    "The project has neither .env nor .env.example; you have to create the file \
                     by hand."
                )
            },
            has_example,
        ));
    } else if env_raw.is_none() {
        out.push(finding(
            Check::EnvUnreadable,
            Severity::Error,
            msg!(".env okunamıyor", ".env cannot be read"),
            msg!(
                "Dosya var ama okunamadı — izin yok, bir klasör ya da metin biçiminde değil.",
                "The file is there but could not be read: no permission, a folder, or not a text \
                 file."
            ),
        ));
    } else if !invalid_lines.is_empty() {
        let list = invalid_lines
            .iter()
            .map(|n| n.to_string())
            .collect::<Vec<_>>()
            .join(", ");
        out.push(finding(
            Check::EnvInvalid,
            Severity::Error,
            msg!(
                ".env Laravel tarafından doğru okunamıyor",
                "Laravel cannot read .env correctly"
            ),
            msg!(
                "Sorunlu satır(lar): {list} — tırnakları ve boşlukları kontrol et",
                "Faulty lines: {list}. Check the quotes and spaces"
            ),
        ));
    }

    let php_available =
        effective_series(site, &ctx.php_installed, ctx.fallback_php.as_deref()).is_some();

    if let Some(text) = env_text {
        if envfile::get(text, "APP_KEY").unwrap_or_default().is_empty() {
            out.push(fixable(
                Check::AppKey,
                Severity::Error,
                msg!("APP_KEY boş", "APP_KEY is empty"),
                msg!(
                    "php artisan key:generate ile üretilebilir.",
                    "php artisan key:generate can create it."
                ),
                php_available,
            ));
        }
    }

    if !site.path.join("vendor/autoload.php").is_file() {
        out.push(fixable(
            Check::Vendor,
            Severity::Error,
            msg!("vendor klasörü yok", "No vendor folder"),
            if ctx.composer_installed && php_available {
                msg!(
                    "composer install çalıştırılabilir.",
                    "composer install can be run."
                )
            } else {
                msg!(
                    "Önce Servisler ekranından Composer ve bir PHP sürümü kur.",
                    "Install Composer and a PHP version on the Services page first."
                )
            },
            ctx.composer_installed && php_available,
        ));
    }

    if let Some(f) = permission_finding(site, &writability(&site.path)) {
        out.push(f);
    }

    if let Some(text) = env_text {
        if !envfile::diff(text, &desired_app_url(ctx)).is_empty() {
            out.push(fixable(
                Check::AppUrl,
                Severity::Warn,
                msg!(
                    "APP_URL site adresiyle uyuşmuyor",
                    "APP_URL does not match the address of the site"
                ),
                msg!(
                    "APP_URL={} olmalı (şu an {}).",
                    "APP_URL should be {} (it is {} now).",
                    ctx.site_url,
                    envfile::get(text, "APP_URL").unwrap_or_default()
                ),
                true,
            ));
        }
        let changes = envfile::diff(text, &desired_database(site, ctx, text));
        if !changes.is_empty() {
            let keys = changes
                .iter()
                .map(|c| c.key.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            out.push(fixable(
                Check::Database,
                Severity::Warn,
                msg!(
                    "DB_* ayarları StackPort MySQL ile uyuşmuyor",
                    "The DB_* settings do not match StackPort's MySQL"
                ),
                msg!(
                    "Güncellenecek satırlar: {keys}.",
                    "Lines to update: {keys}."
                ),
                true,
            ));
        }
        if let Some(mysql) = ctx.mysql.as_ref() {
            if let (true, Some(existing)) = (mysql.running, mysql.databases.as_ref()) {
                let wanted = effective_database(site, text);
                if !existing.iter().any(|db| db == &wanted) {
                    out.push(fixable(
                        Check::DatabaseMissing,
                        Severity::Warn,
                        msg!("Veritabanı yok", "No database"),
                        msg!(
                            "MySQL'de {wanted} adlı veritabanı yok; oluşturulabilir.",
                            "MySQL has no database named {wanted}; it can be created."
                        ),
                        true,
                    ));
                }
            }
        }
    }
}
