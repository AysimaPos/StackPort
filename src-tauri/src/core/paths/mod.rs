use crate::core::text::msg;
use std::path::{Component, Path, PathBuf};

use super::errors::{AppError, AppResult};

mod mysql;
mod nginx;
mod php;
mod sites;
mod ssl;

pub const APP_IDENTIFIER: &str = "com.aysimapos.stackport";

/// Every path under the StackPort root is derived here; nothing else hardcodes layout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    root: PathBuf,
}

impl Paths {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }
    pub fn root(&self) -> &Path {
        &self.root
    }
    pub fn www(&self) -> PathBuf {
        self.root.join("www")
    }
    pub fn services(&self) -> PathBuf {
        self.root.join("services")
    }
    pub fn config(&self) -> PathBuf {
        self.root.join("config")
    }
    pub fn data(&self) -> PathBuf {
        self.root.join("data")
    }
    pub fn ssl(&self) -> PathBuf {
        self.root.join("ssl")
    }
    pub fn logs(&self) -> PathBuf {
        self.root.join("logs")
    }
    pub fn run(&self) -> PathBuf {
        self.root.join("run")
    }
    pub fn bin(&self) -> PathBuf {
        self.root.join("bin")
    }
    pub fn tmp(&self) -> PathBuf {
        self.root.join("tmp")
    }
    pub fn cache_downloads(&self) -> PathBuf {
        self.root.join("cache").join("downloads")
    }
    /// The last online catalog fetched for this root (see `installer::catalog`). A cached copy
    /// under the root, not under the app bundle: the root is what the user owns and removes.
    pub fn manifest_cache(&self) -> PathBuf {
        self.root.join("cache").join("manifest.json")
    }
    /// Everything StackPort backs up lives under here; each kind has its own sub-folder.
    pub fn backups_root(&self) -> PathBuf {
        self.root.join("backups")
    }
    /// Backups of StackPort's own configuration files (`stackport.json`, `sites.json`, the
    /// service configs).
    pub fn backups(&self) -> PathBuf {
        self.backups_root().join("config")
    }
    /// Backups of files outside the root that StackPort edits (`~/.zshrc`, `~/.bash_profile`).
    /// Their own sibling folder, so a shell copy never rotates a config backup out of its
    /// five slots.
    pub fn shell_backups(&self) -> PathBuf {
        self.backups_root().join("shell")
    }
    pub fn node_root(&self) -> PathBuf {
        self.service_root("node")
    }
    pub fn node_dir(&self, version: &str) -> PathBuf {
        self.service_dir("node", version)
    }
    pub fn service_root(&self, id: &str) -> PathBuf {
        self.services().join(id)
    }
    pub fn service_dir(&self, id: &str, version: &str) -> PathBuf {
        self.service_root(id).join(version)
    }
    /// Pid file written by the supervisor for a runtime instance (`php-8.4`, `nginx`).
    pub fn service_pid_file(&self, id: &str) -> PathBuf {
        self.run().join(format!("stackport-{id}.pid"))
    }
    /// Captured stdout/stderr of a supervised daemon.
    pub fn service_out_log(&self, id: &str) -> PathBuf {
        self.logs().join(format!("{id}.out.log"))
    }
    pub fn config_file(&self) -> PathBuf {
        self.config().join("stackport.json")
    }
    pub fn sites_file(&self) -> PathBuf {
        self.config().join("sites.json")
    }
    /// Per-call scratch dir for a root-executed script (a resolver install, a keychain trust
    /// change); holds the script for the length of one admin prompt, swept at boot.
    pub fn privileged_tmp_dir(&self) -> PathBuf {
        self.tmp().join("privileged")
    }
    pub fn layout_dirs(&self) -> Vec<PathBuf> {
        vec![
            self.www(),
            self.services(),
            self.config(),
            self.data(),
            self.ssl(),
            self.logs(),
            self.run(),
            self.bin(),
            self.tmp(),
            self.cache_downloads(),
            self.backups(),
        ]
    }
    pub fn ensure_layout(&self) -> AppResult<()> {
        for dir in self.layout_dirs() {
            std::fs::create_dir_all(&dir).map_err(|e| {
                AppError::io(
                    msg!(
                        "Klasör oluşturulamadı: {}",
                        "Could not create the folder: {}",
                        dir.display()
                    ),
                    e,
                )
            })?;
        }
        Ok(())
    }
    /// Lexical containment check (no filesystem access) — used to keep writes inside the root.
    pub fn contains(&self, path: &Path) -> bool {
        normalize(path).starts_with(normalize(&self.root))
    }
}

/// Collapses `.` and `..` components without touching the filesystem.
pub fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// "8.4.24" -> "8.4"
pub fn php_series(version: &str) -> String {
    let mut parts = version.split('.');
    match (parts.next(), parts.next()) {
        (Some(major), Some(minor)) => format!("{major}.{minor}"),
        _ => version.to_string(),
    }
}

pub fn default_root() -> PathBuf {
    PathBuf::from("/Applications/StackPort")
}

pub fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

pub fn app_support_dir() -> PathBuf {
    home()
        .join("Library")
        .join("Application Support")
        .join(APP_IDENTIFIER)
}

#[cfg(test)]
mod tests;
