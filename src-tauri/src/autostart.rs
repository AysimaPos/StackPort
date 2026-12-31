//! The login item: a LaunchAgent that starts StackPort hidden at login (spec §3.1).
//!
//! `tauri-plugin-autostart` 2.5.1 (verified from source, 2026-09-17):
//!   init(macos_launcher: MacosLauncher, args: Option<Vec<&'static str>>) -> TauriPlugin<R>
//!   MacosLauncher::{LaunchAgent, AppleScript}      (crate root)
//!   trait ManagerExt { fn autolaunch(&self) -> State<'_, AutoLaunchManager> }
//!   AutoLaunchManager::{enable() -> Result<(), Error>, disable() -> Result<(), Error>,
//!                       is_enabled() -> Result<bool, Error>}
//!   `Error` is the plugin's own 2-variant enum (Io | Anyhow(String)): a message, nothing to
//!   match on. `autolaunch()` PANICS when the plugin is not registered, so every call here
//!   goes through `app.try_state::<AutoLaunchManager>()` first.
//!
//! It delegates to `auto-launch` 0.5.0, which writes
//!   $HOME/Library/LaunchAgents/<productName>.plist  ->  ~/Library/LaunchAgents/StackPort.plist
//! with exactly three keys — Label (= "StackPort", NOT the bundle identifier),
//! ProgramArguments ([<canonical exe inside the .app>, "--hidden"]) and RunAtLoad (<true/>).
//! `launchctl` is never called: enable() writes the file, disable() removes it, is_enabled()
//! is `path.exists()`. "Enabled" therefore takes effect at the next login.
//! Because the Label is not our identifier, `is_stackport_agent` recognises the real plist
//! through EXE_MARKER + [`EXE_NAME`]; it matches on CONTENT, never on the file name. The
//! executable inside the bundle is the **crate's** binary — lowercase `stackport`, not the
//! product's `StackPort` (review I1) — so the name is taken from `CARGO_PKG_NAME` rather than
//! spelled out, and compared case-insensitively because APFS is.
//!
//! The `Label` rule stays on our bundle **identifier** and is deliberately not widened to the
//! product name (triage row 92): `auto-launch` writes the product name, so a second copy of the
//! app (`StackPort 2.app`) writes the very same `Label` — matching on it would make that copy's
//! login item ours to delete. A renamed bundle is recognised by its program path or not at all.
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::text::{msg, Pair, Text};

/// The argument the LaunchAgent passes so a login start comes up hidden (spec §3.1).
pub const HIDDEN_FLAG: &str = "--hidden";
/// Part of the bundled executable's path; used to recognise our own LaunchAgent plist.
pub const EXE_MARKER: &str = "StackPort.app/Contents/MacOS/";
/// The file name `tauri-bundler` copies into `Contents/MacOS/`: the crate's own binary name,
/// so this can never drift from the artifact the way a hand-written literal did (review I1).
pub const EXE_NAME: &str = env!("CARGO_PKG_NAME");
/// Why the toggle is dead in a development build (CLAUDE.md §8): `tauri dev` runs an unbundled
/// binary from `target/debug`, and a LaunchAgent pointing there would start something that is
/// not the app the user installed.
pub const DEBUG_REASON: Pair = Pair(
    "Geliştirme sürümünde oturum açılışında başlatma kapalı; derlenmiş .app ile çalışır",
    "Starting at login is off in the development build; it works in the packaged .app",
);
#[cfg(not(debug_assertions))]
const UNKNOWN_REASON: Pair = Pair(
    "Oturum açılışında başlatma durumu okunamadı",
    "The start-at-login state could not be read",
);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LoginItemState {
    /// False in debug builds: the toggle is shown disabled with `reason` under it.
    pub supported: bool,
    pub enabled: bool,
    pub reason: Option<Text>,
}

pub fn launch_agents_dir(home: &Path) -> PathBuf {
    home.join("Library").join("LaunchAgents")
}

/// Matched on content, never on the file name: `tauri-plugin-autostart` derives the plist's
/// name itself, so the uninstall has to recognise the file by what is inside it. Structural,
/// not a bare substring search (fix round 1, F3): `plist` is parsed into a real property list
/// and only two fields decide it — the top-level `Label`, and the executable path (`Program`,
/// else the first `ProgramArguments` string). A foreign LaunchAgent that merely *mentions* our
/// executable path somewhere else (`WatchPaths`, `EnvironmentVariables`, a second
/// `ProgramArguments` entry, even an XML comment) is not touched; parsing structurally rather
/// than scanning raw bytes is what rules all of those out at once. Anything that fails to parse,
/// or whose root is not a dictionary, is not ours.
pub fn is_stackport_agent(plist: &str, identifier: &str, exe_marker: &str) -> bool {
    let Ok(value) = plist::Value::from_reader(std::io::Cursor::new(plist.as_bytes())) else {
        return false;
    };
    agent_matches(&value, identifier, exe_marker)
}

/// The same decision over a parsed plist, whatever it was written as. A LaunchAgent may be a
/// **binary** plist (`bplist00`), which is not UTF-8 at all — `read_to_string` refused those, so
/// our own agent in that form was invisible to the sweep below and survived an uninstall that
/// reported itself finished.
fn agent_matches(value: &plist::Value, identifier: &str, exe_marker: &str) -> bool {
    let Some(dict) = value.as_dictionary() else {
        return false;
    };
    if dict.get("Label").and_then(|v| v.as_string()) == Some(identifier) {
        return true;
    }
    let program = dict.get("Program").and_then(|v| v.as_string()).or_else(|| {
        dict.get("ProgramArguments")
            .and_then(|v| v.as_array())
            .and_then(|args| args.first())
            .and_then(|v| v.as_string())
    });
    // The marker's last component, compared case-insensitively against [`EXE_NAME`]: the
    // bundle ships `stackport` and a case-insensitive volume would answer to `StackPort` for
    // the same file, so both spellings are ours — and nothing else in `Contents/MacOS/` is,
    // because the whole remainder after the marker has to be that one name.
    program.is_some_and(|p| {
        p.rsplit_once(exe_marker)
            .is_some_and(|(_, last)| last.eq_ignore_ascii_case(EXE_NAME))
    })
}

/// Every `.plist` in `~/Library/LaunchAgents` that is ours, read with `plist::Value::from_file`
/// so an XML and a binary plist are recognised alike. A file that cannot be parsed is not ours.
pub fn stackport_agents(home: &Path, identifier: &str, exe_marker: &str) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(launch_agents_dir(home)) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().map(|e| e == "plist").unwrap_or(false))
        .filter(|p| {
            plist::Value::from_file(p)
                .map(|value| agent_matches(&value, identifier, exe_marker))
                .unwrap_or(false)
        })
        .collect()
}

/// What a sweep did: the agents it deleted, and the ones it could not, each with the reason.
#[derive(Debug, Default)]
pub struct AgentSweep {
    pub removed: Vec<PathBuf>,
    pub failed: Vec<(PathBuf, AppError)>,
}

/// Deletes every LaunchAgent plist that is ours and **keeps going** past a failure.
///
/// The loop used to return on the first error, so a second matching agent was never attempted and
/// the caller was told nothing about what had already been removed — the worst of both, because
/// "enabled" is `path.exists()` and half a sweep leaves the login item on. A plist that cannot be
/// parsed is left alone (it is not provably ours). No copy is kept: a plist this rule matches is
/// generated entirely by `tauri-plugin-autostart`/`auto-launch` and holds no user content, so
/// there is nothing in it worth backing up (fix round 1, F3).
pub fn sweep_agents(home: &Path, identifier: &str, exe_marker: &str) -> AgentSweep {
    let mut sweep = AgentSweep::default();
    for file in stackport_agents(home, identifier, exe_marker) {
        match std::fs::remove_file(&file) {
            Ok(()) => sweep.removed.push(file),
            Err(e) => {
                let error = AppError::io(
                    msg!("Silinemedi: {}", "Could not delete: {}", file.display()),
                    e,
                );
                log::warn!(
                    "login item: {} could not be removed: {error}",
                    file.display()
                );
                sweep.failed.push((file, error));
            }
        }
    }
    sweep
}

/// [`sweep_agents`] for the caller that only needs "did it all work": the removed paths, or the
/// first failure — raised only after every agent has been attempted, and with the ones that *were*
/// removed appended to its details, so nothing the sweep did is lost from the log.
///
/// Appended, not assigned (review Minor 6): the failure is an `AppError::io`, whose `details`
/// already hold the OS reason — "Operation not permitted" and "Read-only file system" are the same
/// sentence to a user and two different problems to whoever reads the log.
pub fn remove_agents(home: &Path, identifier: &str, exe_marker: &str) -> AppResult<Vec<PathBuf>> {
    let sweep = sweep_agents(home, identifier, exe_marker);
    let removed = sweep
        .removed
        .iter()
        .map(|p| p.display().to_string())
        .collect::<Vec<_>>()
        .join(", ");
    match sweep.failed.into_iter().next() {
        None => Ok(sweep.removed),
        Some((_, error)) => {
            let reason = error.details.clone().unwrap_or_default();
            Err(error.details(format!("{reason}\nremoved: {removed}")))
        }
    }
}

/// The plugin's handle, or `None` when it is not registered. `ManagerExt::autolaunch()` calls
/// `Manager::state::<T>()`, which **panics** when nothing managed that type — and CLAUDE.md §4.3
/// forbids a production panic — so every release-only function goes through `try_state` first.
#[cfg(not(debug_assertions))]
fn manager(
    app: &tauri::AppHandle,
) -> Option<tauri::State<'_, tauri_plugin_autostart::AutoLaunchManager>> {
    use tauri::Manager;
    app.try_state::<tauri_plugin_autostart::AutoLaunchManager>()
}

#[cfg(not(debug_assertions))]
pub fn state(app: &tauri::AppHandle) -> LoginItemState {
    let Some(autolaunch) = manager(app) else {
        log::warn!("autostart plugin is not registered");
        return LoginItemState {
            supported: false,
            enabled: false,
            reason: Some(UNKNOWN_REASON.into()),
        };
    };
    match autolaunch.is_enabled() {
        Ok(enabled) => LoginItemState {
            supported: true,
            enabled,
            reason: None,
        },
        Err(e) => {
            log::warn!("login item state could not be read: {e}");
            LoginItemState {
                supported: true,
                enabled: false,
                reason: Some(UNKNOWN_REASON.into()),
            }
        }
    }
}

#[cfg(debug_assertions)]
pub fn state(_app: &tauri::AppHandle) -> LoginItemState {
    LoginItemState {
        supported: false,
        enabled: false,
        reason: Some(DEBUG_REASON.into()),
    }
}

#[cfg(not(debug_assertions))]
pub fn set(app: &tauri::AppHandle, enabled: bool) -> AppResult<LoginItemState> {
    let autolaunch = manager(app).ok_or_else(|| {
        AppError::new(
            ErrorKind::Internal,
            msg!(
                "Oturum açılışı eklentisi yüklenmemiş",
                "The start-at-login plugin is not loaded"
            ),
        )
    })?;
    let outcome = match enabled {
        true => autolaunch.enable(),
        false => autolaunch.disable(),
    };
    outcome.map_err(|e| {
        AppError::new(
            ErrorKind::Io,
            match enabled {
                true => msg!(
                    "Oturum açılışında başlatma açılamadı",
                    "Starting at login could not be turned on"
                ),
                false => msg!(
                    "Oturum açılışında başlatma kapatılamadı",
                    "Starting at login could not be turned off"
                ),
            },
        )
        .hint(msg!(
            "Sistem Ayarları → Genel → Giriş Öğeleri altından da kontrol edebilirsin",
            "You can also check it in System Settings → General → Login Items"
        ))
        .details(e.to_string())
    })?;
    Ok(state(app))
}

#[cfg(debug_assertions)]
pub fn set(_app: &tauri::AppHandle, _enabled: bool) -> AppResult<LoginItemState> {
    // Fix round 1, M9: the user did not supply anything invalid — the build simply does not
    // support the feature (and `state()`'s `supported: false` is what actually disables the
    // toggle; this error is the belt-and-braces path behind it).
    Err(AppError::new(ErrorKind::Internal, DEBUG_REASON))
}

#[cfg(test)]
#[path = "autostart_remove_tests.rs"]
mod remove_tests;
#[cfg(test)]
#[path = "autostart_tests.rs"]
mod tests;
