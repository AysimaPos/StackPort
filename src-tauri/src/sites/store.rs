//! `config/sites.json`: stateless load/save with the same atomic-write + rotated-backup
//! discipline as `core::config::ConfigStore`. Callers serialise their mutations with
//! `AppState.sites_ops`; this module deliberately holds no state of its own, so every
//! mutation reads the file fresh and the atomic rename is the only consistency primitive.
use serde::{Deserialize, Serialize};

use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::fsx;
use crate::core::paths::Paths;
use crate::core::text::msg;
use crate::sites::model::Site;

pub const SITES_VERSION: u32 = 1;
const KEEP_BACKUPS: usize = 5;

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SitesFile {
    version: u32,
    #[serde(default)]
    sites: Vec<Site>,
}

fn backups_dir(paths: &Paths) -> std::path::PathBuf {
    paths.backups().join("sites")
}

/// How much of a row's `id` the hint may quote. The id comes out of a file the user edits by
/// hand, so it is untrusted text on its way into a message the UI renders verbatim.
const MAX_LABEL: usize = 40;

/// How a row is named in the hint: its `id`, **debug-quoted and capped**, or its position when
/// the id is empty. Debug-quoting escapes the line breaks and quotes an id like
/// `"shop\nUYARI: bilgisayarını kapat"` would otherwise smuggle into the message as a line of
/// its own, and the cap keeps a megabyte-long id out of the toast.
fn row_label(index: usize, id: &str) -> String {
    if id.is_empty() {
        return format!("#{index}");
    }
    let mut capped: String = id.chars().take(MAX_LABEL).collect();
    if capped.chars().count() < id.chars().count() {
        capped.push('…');
    }
    format!("{capped:?}")
}

/// The error every unusable row raises: it names the row and the field the user has to look at,
/// and carries the English reason as `details` for the log.
fn row_error(label: &str, field: &str, reason: String) -> AppError {
    AppError::new(
        ErrorKind::ConfigInvalid,
        msg!(
            "sites.json içinde geçersiz bir kayıt var",
            "sites.json has an invalid record"
        ),
    )
    .hint(msg!(
        "{label} kaydının {field} alanını düzelt ya da backups/config/sites klasöründeki bir \
         yedeği geri yükle; StackPort bu dosyaya kendiliğinden dokunmaz",
        "Fix the {field} field of the record {label} or restore a backup from \
         backups/config/sites; StackPort does not change this file by itself"
    ))
    .details(reason)
}

/// Every row is re-validated after it deserialises (controller ruling P8 of 2026-09-17). An `id`,
/// a domain or a `maxBodySize` hand-edited into this file otherwise reaches a generated file
/// name, a `remove_dir_all` and the nginx template untouched — "it parsed" is not the same as
/// "it is safe". One bad row refuses the whole file, exactly like unparseable JSON, so the user
/// repairs one thing instead of discovering a half-applied list.
///
/// `id` uniqueness is checked here rather than in `validate_stored` because it is the only rule
/// that spans rows: two sites sharing an id would share a vhost file and delete each other's.
fn validate_rows(paths: &Paths, sites: &[Site]) -> AppResult<()> {
    let mut seen: Vec<&str> = Vec::new();
    for (index, site) in sites.iter().enumerate() {
        let label = row_label(index, &site.id);
        if let Err((field, reason)) = crate::sites::validate::validate_stored(paths, site) {
            return Err(row_error(&label, field, reason));
        }
        if seen.contains(&site.id.as_str()) {
            return Err(row_error(
                &label,
                "id",
                format!("duplicate id {:?} at row #{index}", site.id),
            ));
        }
        seen.push(&site.id);
    }
    Ok(())
}

/// Reads the site list. A missing file is an empty list; **anything we cannot fully understand
/// is an error, and the file is left exactly as it is**. Controller ruling of 2026-09-17:
/// "never overwrite or act on a file you could not parse". Unparseable JSON, a `version` newer
/// than this build and a row that breaks [`validate_rows`] all return `ConfigInvalid` — no
/// backup copy, no rewrite, no silently empty list. Every mutation starts with this call, so a
/// broken file can never be overwritten by a save, and `configure_all` treats the error as
/// "site list unknown" and leaves the generated site files on disk untouched (Tasks 3 and 7).
pub fn load(paths: &Paths) -> AppResult<Vec<Site>> {
    let path = paths.sites_file();
    if !path.exists() {
        return Ok(Vec::new());
    }
    let text = fsx::read_string(&path)?;
    match serde_json::from_str::<SitesFile>(&text) {
        Ok(file) if file.version > SITES_VERSION => Err(AppError::new(
            ErrorKind::ConfigInvalid,
            msg!(
                "sites.json bu StackPort sürümünden yeni",
                "sites.json is newer than this version of StackPort"
            ),
        )
        .hint(msg!(
            "StackPort'u güncelle ya da config/sites.json dosyasını yedekten geri al",
            "Update StackPort or restore config/sites.json from a backup"
        ))
        .details(format!("version {} > {SITES_VERSION}", file.version))),
        Ok(file) => {
            validate_rows(paths, &file.sites)?;
            Ok(file.sites)
        }
        Err(e) => {
            log::error!("unreadable sites.json at {}: {e}", path.display());
            Err(AppError::new(
                ErrorKind::ConfigInvalid,
                msg!("sites.json okunamadı", "sites.json could not be read"),
            )
            .hint(msg!(
                "config/sites.json dosyasını düzelt ya da backups/config/sites klasöründeki bir \
                 yedekle değiştir; StackPort bu dosyaya kendiliğinden dokunmaz",
                "Fix config/sites.json or replace it with a backup from backups/config/sites; \
                 StackPort does not change this file by itself"
            ))
            .details(e.to_string()))
        }
    }
}

/// The tolerant "sites for display" read: the list when it can be had, one `log::error!` and an
/// empty list when it cannot. For read-only surfaces that merely *contribute* site rows to a
/// bigger picture — the Logs page's sources, the SSL page's certificate list, the tray — where a
/// `sites.json` nobody can parse must not take the whole page down with it (controller ruling of
/// 2026-09-17). **Never** for a mutation: everything that writes goes through [`load`] and
/// aborts on its error, so a file we could not parse is never overwritten with an empty one.
pub fn load_or_log(paths: &Paths) -> Vec<Site> {
    load(paths).unwrap_or_else(|e| {
        log::error!("sites.json unusable, an empty site list is used here: {e}");
        Vec::new()
    })
}

/// Backs up the current file, then writes the new list atomically. There is deliberately no
/// re-parse guard here: every caller goes through [`load`] first (under `AppState.sites_ops`),
/// so a file that does not parse has already aborted the operation before this runs.
pub fn save(paths: &Paths, sites: &[Site]) -> AppResult<()> {
    let path = paths.sites_file();
    let file = SitesFile {
        version: SITES_VERSION,
        sites: sites.to_vec(),
    };
    let json = serde_json::to_string_pretty(&file)?;
    fsx::backup_file(&path, &backups_dir(paths), KEEP_BACKUPS)?;
    fsx::write_atomic_str(&path, &json)
}

pub fn find<'a>(sites: &'a [Site], id: &str) -> Option<&'a Site> {
    sites.iter().find(|s| s.id == id)
}

#[cfg(test)]
#[path = "store_load_tests.rs"]
mod load_tests;
#[cfg(test)]
#[path = "store_write_tests.rs"]
mod write_tests;
