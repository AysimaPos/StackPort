//! What other local-development tools have left on this machine.
//!
//! Everything here is **reported** with the exact command a user could run; StackPort never
//! removes another tool's files and never runs the command itself (Global Constraints).
use std::path::Path;
use std::time::Duration;

use crate::core::shellquote::{shell_quote, shell_quote_str};
use crate::core::text::{msg, Text};
use crate::process::cmd::CommandRunner;

/// Relative to [`super::DoctorCtx::system_root`], never absolute: `Path::join` would throw the
/// base away and the doctor would be probing the real machine again (review I5).
pub(super) const BREW_PATHS: [&str; 2] = ["opt/homebrew/bin/brew", "usr/local/bin/brew"];
const BREW_TIMEOUT: Duration = Duration::from_secs(20);

/// Homebrew services that would fight StackPort for a port.
pub const BREW_WATCHED: [&str; 6] = ["nginx", "mysql", "mariadb", "dnsmasq", "httpd", "php"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Leftover {
    pub tool: String,
    pub detail: Text,
    /// The command the **user** can run. StackPort never runs it.
    pub command: Option<String>,
}

pub fn brew_leftovers(json: &str) -> Vec<Leftover> {
    let Ok(list) = serde_json::from_str::<Vec<serde_json::Value>>(json) else {
        return Vec::new();
    };
    list.iter()
        .filter_map(|entry| {
            let name = entry.get("name")?.as_str()?;
            if entry.get("status").and_then(|s| s.as_str()) != Some("started") {
                return None;
            }
            let watched = BREW_WATCHED
                .iter()
                .any(|w| name == *w || name.starts_with(&format!("{w}@")));
            if !watched {
                return None;
            }
            Some(Leftover {
                tool: "Homebrew".into(),
                detail: msg!(
                    "brew servisi çalışıyor: {name}",
                    "brew service running: {name}"
                ),
                command: Some(format!("brew services stop {}", shell_quote_str(name))),
            })
        })
        .collect()
}

/// Every place `brew` could be, under `system_root`. `/` in production, a temp directory in
/// tests (review I5).
pub fn brew_candidates(system_root: &Path) -> Vec<std::path::PathBuf> {
    BREW_PATHS.iter().map(|rel| system_root.join(rel)).collect()
}

/// Folders and files other local-development tools leave behind. Existence only — nothing is
/// opened, moved or deleted.
pub fn leftover_paths(home: &Path, system_root: &Path) -> Vec<Leftover> {
    let in_home: [(&str, &str); 3] = [
        ("FlyEnv", "Library/FlyEnv"),
        ("Herd", "Library/Application Support/Herd"),
        ("Valet", ".config/valet"),
    ];
    let in_system: [(&str, &str); 5] = [
        ("Herd", "Applications/Herd.app"),
        ("ServBay", "Applications/ServBay"),
        ("FlyEnv", "Applications/FlyEnv.app"),
        ("MAMP", "Applications/MAMP"),
        ("XAMPP", "Applications/XAMPP"),
    ];
    let mut out = Vec::new();
    for (tool, rel) in in_home {
        let path = home.join(rel);
        if path.exists() {
            out.push(Leftover {
                tool: tool.into(),
                detail: path.display().to_string().into(),
                command: Some(format!("rm -rf {}", shell_quote(&path))),
            });
        }
    }
    for (tool, rel) in in_system {
        let path = system_root.join(rel);
        if path.exists() {
            out.push(Leftover {
                tool: tool.into(),
                detail: path.display().to_string().into(),
                // Reveal, never remove (review M8). An application bundle is the user's to
                // uninstall however that tool wants to be uninstalled, so the row leads to
                // Finder instead of offering an `rm -rf` — but it does lead somewhere, which
                // is what spec §4.11 asks of every finding.
                command: Some(format!("open -R {}", shell_quote(&path))),
            });
        }
    }
    let daemon = system_root.join("Library/LaunchDaemons/com.flyenv.helper.plist");
    if daemon.exists() {
        out.push(Leftover {
            tool: "FlyEnv".into(),
            detail: format!("root LaunchDaemon: {}", daemon.display()).into(),
            command: Some(format!(
                "sudo launchctl bootout system/com.flyenv.helper; sudo rm {}",
                shell_quote(&daemon)
            )),
        });
    }
    out
}

/// Asks Homebrew what it is running, but only where Homebrew exists. A machine without it,
/// or a `brew` that fails or times out, contributes no facts at all.
///
/// `candidates` comes from [`super::DoctorCtx::brew`], so a test points it at temp paths that
/// do not exist and neither the probe nor the call ever happens (review I5).
pub(super) fn brew_services(
    runner: &dyn CommandRunner,
    candidates: &[std::path::PathBuf],
) -> Vec<Leftover> {
    let Some(brew) = candidates.iter().find(|p| p.is_file()) else {
        return Vec::new();
    };
    let brew = brew.to_string_lossy().into_owned();
    let args: Vec<String> = ["services", "list", "--json"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    match runner.run(&brew, &args, None, BREW_TIMEOUT) {
        Ok(out) if out.success() => brew_leftovers(&out.stdout),
        Ok(out) => {
            log::debug!("doctor: brew services list failed: {}", out.stderr);
            Vec::new()
        }
        Err(e) => {
            log::debug!("doctor: brew services list could not run: {e}");
            Vec::new()
        }
    }
}

#[cfg(test)]
#[path = "leftovers_tests.rs"]
mod tests;
