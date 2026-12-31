//! Save pipeline for the user-owned `my.cnf` of a series: validate the candidate against the
//! real `mysqld` binary on a scratch copy → back up the live file → atomic write. Mirrors
//! `php::editing`.
use std::path::{Path, PathBuf};

use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::fsx;
use crate::core::paths::Paths;
use crate::core::text::msg;
use crate::mysql::cnf::{apply_settings, has_include_directive, server_option, MysqlSettings};
use crate::mysql::validate::{validate_config, validate_series};
use crate::process::cmd::SystemRunner;

const KEEP_BACKUPS: usize = 5;
/// The macOS default and the template's own value — used when a candidate or the live file
/// doesn't mention the key at all, so a candidate that simply omits the line is not treated as a
/// change.
const DEFAULT_LOWER_CASE_TABLE_NAMES: &str = "2";

pub fn read_cnf(paths: &Paths, series: &str) -> AppResult<String> {
    validate_series(series)?;
    fsx::read_string(&paths.mysql_cnf(series))
}

/// Writes `text` as `my.cnf` inside a fresh, uniquely named scratch directory under
/// `tmp/mysql/validate/`, so two overlapping validations (Test and Save clicked quickly, or two
/// commands in flight) never race on the same candidate file. The caller removes the whole
/// directory (`path.parent()`) once it is done with it.
fn write_candidate(paths: &Paths, text: &str) -> AppResult<PathBuf> {
    let dir = paths
        .mysql_tmp_dir()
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
    let path = dir.join("my.cnf");
    if let Err(e) = fsx::write_atomic_str(&path, text) {
        let _ = std::fs::remove_dir_all(&dir);
        return Err(e);
    }
    Ok(path)
}

/// Raw my.cnf text: reject a `lower_case_table_names` change → validate on a scratch copy →
/// back up the live file → write. A rejected candidate changes nothing and leaves no scratch
/// directory (nor a backup) behind.
pub fn save_cnf(paths: &Paths, mysqld: &Path, series: &str, text: &str) -> AppResult<String> {
    validate_series(series)?;
    // Refused before anything else, including `mysqld --validate-config` (which would happily
    // accept it): a file that pulls in another one has values StackPort never read, so neither
    // the `lower_case_table_names` lock below nor the socket/port the client uses can be
    // trusted. mysqld would follow the include; we would not.
    if has_include_directive(text) {
        return Err(AppError::new(
            ErrorKind::ConfigInvalid,
            msg!(
                "StackPort my.cnf içinde !include desteklemez",
                "StackPort does not support !include in my.cnf"
            ),
        )
        .hint(msg!(
            "Ayarları doğrudan bu dosyaya yaz",
            "Write the settings in this file directly"
        )));
    }
    let target = paths.mysql_cnf(series);
    if target.exists() {
        let live = fsx::read_string(&target)?;
        let live_value = server_option(&live, Some(series), "lower_case_table_names")
            .unwrap_or_else(|| DEFAULT_LOWER_CASE_TABLE_NAMES.to_string());
        let candidate_value = server_option(text, Some(series), "lower_case_table_names")
            .unwrap_or_else(|| DEFAULT_LOWER_CASE_TABLE_NAMES.to_string());
        // A candidate that repairs the value back to the default is always allowed, even when
        // the live file disagrees: StackPort always initializes with `--no-defaults`
        // (`mysql/init.rs`), so the data dictionary on macOS holds
        // `DEFAULT_LOWER_CASE_TABLE_NAMES` regardless of what a live my.cnf says. A live file
        // already broken to another value — a hand edit, or a raw-editor save made before this
        // check existed — would otherwise be stuck with mysqld refusing to start, with no way
        // back to the default short of editing the file outside the app.
        if candidate_value != live_value && candidate_value != DEFAULT_LOWER_CASE_TABLE_NAMES {
            return Err(AppError::new(
                ErrorKind::ConfigInvalid,
                msg!(
                    "lower_case_table_names veri dizini oluşturulduktan sonra değiştirilemez",
                    "lower_case_table_names cannot be changed once the data directory exists"
                ),
            )
            .hint(msg!(
                "Değeri önceki haline (genellikle 2) geri al",
                "Set it back to its previous value (usually 2)"
            )));
        }
    }
    let candidate = write_candidate(paths, text)?;
    let result = validate_config(&SystemRunner, mysqld, &candidate);
    if let Some(dir) = candidate.parent() {
        let _ = std::fs::remove_dir_all(dir);
    }
    let output = result?;
    fsx::backup_file(
        &target,
        &paths.backups().join("mysql").join(series),
        KEEP_BACKUPS,
    )?;
    fsx::write_atomic_str(&target, text)?;
    Ok(output)
}

/// Form values rewritten into the current my.cnf (managed keys only), then saved like raw text.
pub fn save_settings(
    paths: &Paths,
    mysqld: &Path,
    series: &str,
    port: u16,
    settings: &MysqlSettings,
) -> AppResult<String> {
    settings.validate()?;
    let current = read_cnf(paths, series)?;
    save_cnf(
        paths,
        mysqld,
        series,
        &apply_settings(&current, series, port, settings),
    )
}

#[cfg(test)]
#[path = "editing_tests.rs"]
mod tests;
