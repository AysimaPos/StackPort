use crate::core::text::msg;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

use serde::{Deserialize, Serialize};

use super::errors::{AppError, AppResult};
use super::fsx;
use super::lang::{self, Language};
use super::paths::{app_support_dir, Paths};

/// The shape of the file, next door (addendum A7): `AppConfig` and everything it is made of.
#[path = "config_model.rs"]
mod model;
pub use model::*;

const KEEP_BACKUPS: usize = 5;

/// In-memory copy of `config/stackport.json` with atomic, backed-up writes.
pub struct ConfigStore {
    path: PathBuf,
    backups_dir: PathBuf,
    inner: RwLock<AppConfig>,
}

impl ConfigStore {
    /// Loads `config/stackport.json`. An unreadable file is never a dead end: it is backed up,
    /// logged and replaced by the defaults, so the app still starts.
    pub fn load_or_default(paths: &Paths) -> AppResult<Self> {
        let path = paths.config_file();
        let backups_dir = paths.backups();
        // One `exists()`, not two: a file that appears between the two calls would otherwise
        // decide half the question each way.
        let exists = path.exists();
        // Three reasons to write the file back, and only these three: it is not there yet, it
        // could not be read, or [`repair_in_place`] had to change something. A file we merely
        // read keeps the bytes (and the mtime) the user typed.
        let mut rewrite = !exists;
        // Of those three, only the repair replaces bytes the user typed themselves, so only the
        // repair owes them a copy (CLAUDE.md §4.3). An absent file has nothing to back up, and
        // the unparseable branch below takes its own.
        let mut repaired = false;
        let config = match exists {
            false => AppConfig::default(),
            true => match serde_json::from_str::<AppConfig>(&fsx::read_string(&path)?) {
                Ok(mut config) => {
                    // Repair, never reject: a hand edit that upper-cases a TLD or types a
                    // four-digit `maxRestarts` is fixed and logged, and the repaired file is
                    // persisted straight away so the *next* hand edit starts from a valid one.
                    // No `settings:changed` event — this runs at load time, before the webview
                    // is listening.
                    repaired = repair_in_place(&mut config) > 0;
                    rewrite |= repaired;
                    config
                }
                Err(e) => {
                    log::error!(
                        "unreadable config at {}: {e} — backing it up and starting from defaults",
                        path.display()
                    );
                    match fsx::backup_file(&path, &backups_dir, KEEP_BACKUPS) {
                        Ok(Some(backup)) => {
                            log::error!("broken config saved as {}", backup.display())
                        }
                        Ok(None) => {}
                        Err(e) => log::error!("could not back up the broken config: {e}"),
                    }
                    rewrite = true;
                    AppConfig::default()
                }
            },
        };
        if repaired {
            // A backup we could not take is not a reason to refuse to start — but the repaired
            // config is then the only copy, so it is logged at error, not at warn.
            match fsx::backup_file(&path, &backups_dir, KEEP_BACKUPS) {
                Ok(Some(backup)) => log::warn!(
                    "config repaired; the file as it was is kept at {}",
                    backup.display()
                ),
                Ok(None) => {}
                Err(e) => log::error!("could not back up the config before repairing it: {e}"),
            }
        }
        speak(&config);
        let store = Self {
            path,
            backups_dir,
            inner: RwLock::new(config),
        };
        if rewrite {
            store.save(&store.get())?;
        } else {
            store.tighten_mode();
        }
        Ok(store)
    }

    /// Re-applies `0600` to a config file other accounts can read.
    ///
    /// The file holds `mysql.rootPassword` in plaintext and every write of it goes out `0600`;
    /// load used to rewrite it on every start and so re-applied the mode as a side effect. Now
    /// that a healthy config is left alone, a file recreated by `cp` or `>` under the default
    /// umask would keep `0644` until the next settings save. Only the group/other bits are
    /// looked at, so a user who deliberately made it `0400` keeps that.
    ///
    /// Not a content write: the bytes and the mtime the previous test asserts are untouched.
    fn tighten_mode(&self) {
        use std::os::unix::fs::PermissionsExt;
        let Ok(meta) = std::fs::metadata(&self.path) else {
            return;
        };
        if meta.permissions().mode() & 0o077 == 0 {
            return;
        }
        match fsx::set_mode(&self.path, 0o600) {
            Ok(()) => log::warn!(
                "{} was readable by other accounts; tightened to 0600",
                self.path.display()
            ),
            Err(e) => log::error!("could not tighten the config file's permissions: {e}"),
        }
    }

    pub fn get(&self) -> AppConfig {
        self.inner.read().map(|c| c.clone()).unwrap_or_default()
    }

    pub fn update<F: FnOnce(&mut AppConfig)>(&self, f: F) -> AppResult<AppConfig> {
        self.try_update(|config| {
            f(config);
            Ok(())
        })
    }

    /// Like [`update`](Self::update) for a mutation that can fail: when `f` returns an error
    /// nothing is backed up, written or changed in memory, and the error reaches the caller.
    pub fn try_update<F: FnOnce(&mut AppConfig) -> AppResult<()>>(
        &self,
        f: F,
    ) -> AppResult<AppConfig> {
        // The write guard is held through the backup + save, not just the mutation, so
        // concurrent update() calls fully serialize and cannot persist out of order
        // (lost-update). Both operations are synchronous filesystem I/O with no `.await`,
        // so holding a std RwLock guard across them is safe.
        let mut guard = self.inner.write().map_err(|_| {
            AppError::internal(msg!(
                "Ayar kilidi bozuldu (poisoned)",
                "The settings lock is broken (poisoned)"
            ))
        })?;
        let mut next = guard.clone();
        f(&mut next)?;
        fsx::backup_file(&self.path, &self.backups_dir, KEEP_BACKUPS)?;
        self.save(&next)?;
        *guard = next;
        speak(&guard);
        Ok(guard.clone())
    }

    fn save(&self, config: &AppConfig) -> AppResult<()> {
        let json = serde_json::to_string_pretty(config)?;
        fsx::write_atomic_with_mode(&self.path, json.as_bytes(), 0o600)
    }
}

/// Every message the backend words from here on is in the language of this config.
fn speak(config: &AppConfig) {
    lang::set(Language::from_code(&config.language));
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppPointer {
    pub root_path: PathBuf,
}

pub fn pointer_file() -> PathBuf {
    app_support_dir().join("app.json")
}

pub fn load_pointer_from(file: &Path) -> AppResult<Option<AppPointer>> {
    if !file.exists() {
        return Ok(None);
    }
    Ok(Some(serde_json::from_str(&fsx::read_string(file)?)?))
}

pub fn save_pointer_to(file: &Path, root: &Path) -> AppResult<()> {
    let pointer = AppPointer {
        root_path: root.to_path_buf(),
    };
    fsx::write_atomic_str(file, &serde_json::to_string_pretty(&pointer)?)
}

#[cfg(test)]
#[path = "config_repair_tests.rs"]
mod repair_tests;
#[cfg(test)]
#[path = "config_tests.rs"]
mod tests;
