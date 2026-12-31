//! Save pipeline for the user-owned `php.ini` and `php-fpm.conf` of a series:
//! validate the candidate with the real binary → back up → atomic write.
use std::path::{Path, PathBuf};

use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::fsx;
use crate::core::paths::Paths;
use crate::core::text::msg;
use crate::php::ini::{apply_settings, PhpIniSettings};
use crate::php::pool::{apply_pool, validate_pool, FpmPoolSettings};
use crate::php::validate::{php_fpm_check, php_ini_check};
use crate::services::php::PhpPackage;
use crate::services::traits::Package;

const KEEP_BACKUPS: usize = 5;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhpBinaries {
    pub version: String,
    pub php: PathBuf,
    pub php_fpm: PathBuf,
}

/// The newest installed version of `series` — the one php-fpm runs.
pub fn php_binaries(paths: &Paths, series: &str) -> AppResult<PhpBinaries> {
    PhpPackage
        .installed(paths)
        .into_iter()
        .find(|v| v.series.as_deref() == Some(series))
        .map(|v| PhpBinaries {
            version: v.version,
            php: v.path.join("bin/php"),
            php_fpm: v.path.join("sbin/php-fpm"),
        })
        .ok_or_else(|| {
            AppError::new(
                ErrorKind::NotInstalled,
                msg!("PHP {series} kurulu değil", "PHP {series} is not installed"),
            )
            // Reached from the PHP page, from a site's doctor fix and from `save_then_reload`:
            // in every one of them "not installed" is a dead end without the one sentence that
            // says where to install it.
            .hint(msg!(
                "Servisler ekranından bir PHP sürümü kur.",
                "Install a PHP version on the Services page."
            ))
        })
}

pub fn ini_path(paths: &Paths, series: &str) -> PathBuf {
    paths.php_config_dir(series).join("php.ini")
}

pub fn fpm_path(paths: &Paths, series: &str) -> PathBuf {
    paths.php_config_dir(series).join("php-fpm.conf")
}

fn backups_dir(paths: &Paths, series: &str) -> PathBuf {
    paths.backups().join("php").join(series)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhpConfigFiles {
    pub ini: String,
    pub fpm: String,
}

pub fn read_files(paths: &Paths, series: &str) -> AppResult<PhpConfigFiles> {
    Ok(PhpConfigFiles {
        ini: fsx::read_string(&ini_path(paths, series))?,
        fpm: fsx::read_string(&fpm_path(paths, series))?,
    })
}

/// Writes `text` as `name` inside a fresh, uniquely named scratch directory under
/// `.../validate/`, so two overlapping validations (Test and Save clicked quickly, or two
/// commands in flight) never race on the same candidate file. The caller removes the whole
/// directory (`path.parent()`) once it is done with it.
fn write_candidate(paths: &Paths, series: &str, name: &str, text: &str) -> AppResult<PathBuf> {
    let dir = paths
        .php_tmp_dir(series)
        .join("validate")
        .join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir_all(&dir).map_err(|e| {
        AppError::io(
            msg!(
                "Doğrulama klasörü oluşturulamadı",
                "The folder for the validation could not be created"
            ),
            e,
        )
    })?;
    let path = dir.join(name);
    if let Err(e) = fsx::write_atomic_str(&path, text) {
        // The dir exists but is otherwise unused by anyone else — clean it up rather than
        // leaving an empty scratch dir behind (mirrors `nginx::editing`'s cleanup-on-every-path).
        let _ = std::fs::remove_dir_all(&dir);
        return Err(e);
    }
    Ok(path)
}

fn commit(paths: &Paths, series: &str, target: &Path, text: &str) -> AppResult<()> {
    fsx::backup_file(target, &backups_dir(paths, series), KEEP_BACKUPS)?;
    fsx::write_atomic_str(target, text)
}

/// Raw php.ini text: validate → back up → write. A rejected candidate changes nothing.
pub fn save_ini(paths: &Paths, bins: &PhpBinaries, series: &str, text: &str) -> AppResult<String> {
    let candidate = write_candidate(paths, series, "php.ini", text)?;
    let result = php_ini_check(&bins.php, &candidate);
    if let Some(dir) = candidate.parent() {
        let _ = std::fs::remove_dir_all(dir);
    }
    let output = result?;
    commit(paths, series, &ini_path(paths, series), text)?;
    Ok(output)
}

/// Form values rewritten into the current php.ini (managed keys only), then saved like raw text.
pub fn save_settings(
    paths: &Paths,
    bins: &PhpBinaries,
    series: &str,
    settings: &PhpIniSettings,
) -> AppResult<String> {
    let current = fsx::read_string(&ini_path(paths, series))?;
    save_ini(paths, bins, series, &apply_settings(&current, settings))
}

/// Pool form → php-fpm.conf: range rules first, then `php-fpm -t` on the candidate.
pub fn save_pool(
    paths: &Paths,
    bins: &PhpBinaries,
    series: &str,
    pool: &FpmPoolSettings,
) -> AppResult<String> {
    validate_pool(pool)?;
    let current = fsx::read_string(&fpm_path(paths, series))?;
    let text = apply_pool(&current, pool);
    let candidate = write_candidate(paths, series, "php-fpm.conf", &text)?;
    let result = php_fpm_check(
        &bins.php_fpm,
        &candidate,
        &ini_path(paths, series),
        paths.root(),
    );
    if let Some(dir) = candidate.parent() {
        let _ = std::fs::remove_dir_all(dir);
    }
    let output = result?;
    commit(paths, series, &fpm_path(paths, series), &text)?;
    Ok(output)
}

/// Puts `php.ini.default` back through the same validated path (so a backup is taken).
pub fn reset_ini(paths: &Paths, bins: &PhpBinaries, series: &str) -> AppResult<String> {
    let text = fsx::read_string(&paths.php_config_dir(series).join("php.ini.default"))?;
    save_ini(paths, bins, series, &text)
}

#[cfg(test)]
#[path = "editing_tests.rs"]
mod tests;
