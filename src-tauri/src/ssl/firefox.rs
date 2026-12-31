//! Firefox's `EnterprisePoliciesEnabled` + `Certificates.Install` policy via `defaults`/`plutil` (Plan 04, Task 6).
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Serialize;
use serde_json::{Map, Value};

use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::paths::home;
use crate::core::text::{msg, Text};
use crate::process::cmd::{CmdOutput, CommandRunner};

pub const FIREFOX_DOMAIN: &str = "org.mozilla.firefox";

const DEFAULTS_BIN: &str = "/usr/bin/defaults";
const PLUTIL_BIN: &str = "/usr/bin/plutil";
const TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FirefoxPolicy {
    pub installed: bool,
    pub enterprise_enabled: bool,
    pub ca_installed: bool,
}

/// The only function here that looks at the real filesystem, not `runner`.
pub fn firefox_installed() -> bool {
    Path::new("/Applications/Firefox.app").exists() || firefox_in_home().exists()
}

fn firefox_in_home() -> PathBuf {
    home().join("Applications").join("Firefox.app")
}

fn defaults(runner: &dyn CommandRunner, args: &[&str]) -> AppResult<CmdOutput> {
    runner.run(DEFAULTS_BIN, &to_args(args), None, TIMEOUT)
}

fn plutil(runner: &dyn CommandRunner, args: &[&str], stdin: &[u8]) -> AppResult<CmdOutput> {
    runner.run(PLUTIL_BIN, &to_args(args), Some(stdin), TIMEOUT)
}

fn to_args(args: &[&str]) -> Vec<String> {
    args.iter().map(|s| s.to_string()).collect()
}

fn path_str(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn read_enterprise_enabled(runner: &dyn CommandRunner) -> AppResult<bool> {
    let args = ["read", FIREFOX_DOMAIN, "EnterprisePoliciesEnabled"];
    let out = defaults(runner, &args)?;
    Ok(out.success() && out.stdout.trim() == "1")
}

fn write_enterprise_enabled(runner: &dyn CommandRunner) -> AppResult<()> {
    let args = [
        "write",
        FIREFOX_DOMAIN,
        "EnterprisePoliciesEnabled",
        "-bool",
        "TRUE",
    ];
    let out = defaults(runner, &args)?;
    require_success(
        out,
        msg!(
            "Firefox politikaları etkinleştirilemedi",
            "The Firefox policies could not be turned on"
        ),
    )
}

/// Both `defaults write` call sites share this: success is `()`, failure keeps stderr for the log.
fn require_success(out: CmdOutput, message: Text) -> AppResult<()> {
    if out.success() {
        Ok(())
    } else {
        Err(AppError::new(ErrorKind::ProcessFailed, message).details(out.stderr))
    }
}

/// The `Certificates` dict as JSON; empty when the domain or the key is missing (both look alike).
fn read_certificates_dict(runner: &dyn CommandRunner) -> AppResult<Map<String, Value>> {
    let export = defaults(runner, &["export", FIREFOX_DOMAIN, "-"])?;
    if !export.success() {
        return Ok(Map::new());
    }
    let extract = plutil(
        runner,
        &["-extract", "Certificates", "json", "-o", "-", "-"],
        export.stdout.as_bytes(),
    )?;
    if !extract.success() {
        return Ok(Map::new());
    }
    match serde_json::from_str(&extract.stdout) {
        Ok(Value::Object(map)) => Ok(map),
        _ => Ok(Map::new()),
    }
}

/// Non-string entries are dropped: ignored here, and lost on the next write of this `Vec`.
fn install_list(dict: &Map<String, Value>) -> Vec<String> {
    let Some(items) = dict.get("Install").and_then(Value::as_array) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|v| v.as_str().map(str::to_string))
        .collect()
}

fn write_install_list(runner: &dyn CommandRunner, list: &[String]) -> AppResult<()> {
    let literal = plist_array_literal(list);
    let args = [
        "write",
        FIREFOX_DOMAIN,
        "Certificates",
        "-dict-add",
        "Install",
        &literal,
    ];
    let out = defaults(runner, &args)?;
    require_success(
        out,
        msg!(
            "Firefox güven listesi güncellenemedi",
            "The Firefox trust list could not be updated"
        ),
    )
}

fn escape_plist_string(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

/// Plist array literal for `-dict-add Install`: `( "p1", "p2" )`, or `( )` when empty.
fn plist_array_literal(items: &[String]) -> String {
    if items.is_empty() {
        return "( )".to_string();
    }
    let quoted: Vec<String> = items
        .iter()
        .map(|item| format!("\"{}\"", escape_plist_string(item)))
        .collect();
    format!("( {} )", quoted.join(", "))
}

/// Never fails on a missing domain/key — that just means nothing is installed yet.
/// `installed` is a **parameter**, not a probe of this module's own (item 24): the doctor is
/// handed a scratch `system_root` and `home` precisely so its facts describe the machine it was
/// given, and this function used to read the real `/Applications/Firefox.app` behind its back.
/// `doctor::facts::trust` already threw the answer away and substituted its own — this makes
/// that explicit instead of leaving a field whose value is a trap. Production callers pass
/// [`firefox_installed`].
pub fn read_policy(
    runner: &dyn CommandRunner,
    ca_pem: &Path,
    installed: bool,
) -> AppResult<FirefoxPolicy> {
    let ca_path = path_str(ca_pem);
    let enterprise_enabled = read_enterprise_enabled(runner)?;
    let dict = read_certificates_dict(runner)?;
    let ca_installed = install_list(&dict).iter().any(|p| p == &ca_path);
    Ok(FirefoxPolicy {
        installed,
        enterprise_enabled,
        ca_installed,
    })
}

/// Enables enterprise policies and adds the CA to the install list, each only if needed —
/// idempotent. Returns `true` iff it switched `EnterprisePoliciesEnabled` on just now (the
/// caller uses this to word the "restart Firefox" hint).
///
/// The Install list is written FIRST and `EnterprisePoliciesEnabled` SECOND: a failure between
/// the two calls must never leave "policies enforced, CA not installed" — Firefox would then be
/// running under enterprise policies that do not contain StackPort's root, which is strictly
/// worse than the CA sitting in a list no policy has switched on yet. Both orders carry the same
/// partial-failure risk; only their outcomes differ, so this ordering is not arbitrary.
pub fn apply_policy(runner: &dyn CommandRunner, ca_pem: &Path) -> AppResult<bool> {
    let already_enabled = read_enterprise_enabled(runner)?;
    let ca_path = path_str(ca_pem);
    let dict = read_certificates_dict(runner)?;
    let mut list = install_list(&dict);
    if !list.iter().any(|p| p == &ca_path) {
        list.push(ca_path);
        write_install_list(runner, &list)?;
    }
    if !already_enabled {
        write_enterprise_enabled(runner)?;
    }
    Ok(!already_enabled)
}

/// Drops the whole `Certificates` key only once nothing else is left in it. `disable_enterprise`
/// also turns `EnterprisePoliciesEnabled` back off; a `delete` of an already-missing key is fine.
///
/// Returns `true` iff a `defaults` call was actually made to remove something of ours — `false`
/// when the CA was not in the Install list and `disable_enterprise` was not requested, so the
/// caller (and the toast it shows) never reports success for a no-op.
pub fn remove_policy(
    runner: &dyn CommandRunner,
    ca_pem: &Path,
    disable_enterprise: bool,
) -> AppResult<bool> {
    let ca_path = path_str(ca_pem);
    let dict = read_certificates_dict(runner)?;
    let mut list = install_list(&dict);
    let mut changed = false;
    if let Some(pos) = list.iter().position(|p| p == &ca_path) {
        list.remove(pos);
        let has_other_keys = dict.keys().any(|key| key != "Install");
        if list.is_empty() && !has_other_keys {
            defaults(runner, &["delete", FIREFOX_DOMAIN, "Certificates"])?;
        } else {
            write_install_list(runner, &list)?;
        }
        changed = true;
    }
    if disable_enterprise {
        let args = ["delete", FIREFOX_DOMAIN, "EnterprisePoliciesEnabled"];
        defaults(runner, &args)?;
        changed = true;
    }
    Ok(changed)
}

#[cfg(test)]
#[path = "firefox_tests.rs"]
mod tests;
