use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, State};
use tauri_plugin_opener::OpenerExt;

use super::blocking;
use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::paths::Paths;
use crate::core::state::AppState;
use crate::core::text::msg;
use crate::process::cmd::CommandRunner;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemInfo {
    pub os_version: String,
    pub arch: String,
    pub clt_installed: bool,
    pub disk_free_bytes: u64,
    pub root_path: Option<String>,
    pub app_version: String,
}

fn sw_vers() -> String {
    Command::new("/usr/bin/sw_vers")
        .arg("-productVersion")
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_else(|| "?".into())
}

/// Pure predicate: the CLT clang exists at its fixed path, or an Xcode install's own
/// toolchain (`xcode-select -p`'s developer dir) has one. No command execution in here —
/// that stays in `clt_installed`, so this is unit-testable with plain temp dirs.
pub fn clt_installed_with(clang: &Path, developer_dir: Option<PathBuf>) -> bool {
    clang.exists()
        || developer_dir
            .map(|d| d.join("usr/bin/clang").exists())
            .unwrap_or(false)
}

/// `xcode-select -p` prints the active developer directory; empty/non-zero means none set.
fn xcode_developer_dir() -> Option<PathBuf> {
    let out = Command::new("/usr/bin/xcode-select")
        .arg("-p")
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!text.is_empty()).then(|| PathBuf::from(text))
}

pub fn clt_installed() -> bool {
    clt_installed_with(
        Path::new("/Library/Developer/CommandLineTools/usr/bin/clang"),
        xcode_developer_dir(),
    )
}

/// Parses `df -k` output. Public so the parser is testable without running df.
///
/// `df` puts Available in the fourth field of the row under the header, and wraps a device name
/// that is wider than its column onto a line of its own — so a row with fewer than six fields is
/// half a row and is joined with the next one. Anything it cannot read (no row at all, a row that
/// never reaches a fourth field, a field that is not a number) is `None`, and `probe` is here so
/// the debug line says which volume was being asked about.
pub fn parse_df_k(stdout: &str, probe: &Path) -> Option<u64> {
    /// Filesystem, blocks, used, available, capacity, mount point — the narrowest `df` row.
    const MIN_FIELDS: usize = 6;
    const AVAILABLE_COLUMN: usize = 3;

    let mut row = String::new();
    for line in stdout.lines().skip(1) {
        if !row.is_empty() {
            row.push(' ');
        }
        row.push_str(line.trim());
        if row.split_whitespace().count() >= MIN_FIELDS {
            break;
        }
    }
    let Some(field) = row.split_whitespace().nth(AVAILABLE_COLUMN) else {
        log::debug!("df -k {}: no available column in {row:?}", probe.display());
        return None;
    };
    let Ok(blocks) = field.parse::<u64>() else {
        log::debug!(
            "df -k {}: available column {field:?} is not a number",
            probe.display()
        );
        return None;
    };
    blocks.checked_mul(1024)
}

/// Free bytes on the volume holding `path` (via `df -k`).
///
/// **0 means "unknown", not "full".** `installer::disk::preflight_disk` reads it that way
/// (Task 2's ruling): a `df` that did not answer lets the install go ahead rather than refusing
/// it on no evidence. Keep that contract if this ever grows a caller that wants to act on a low
/// number — the signature says `u64`, not `Option<u64>`, precisely so nobody has to unwrap it.
///
/// Blocking (it shells out): every caller reaches it from inside `commands::blocking` or a
/// `spawn_blocking` body.
pub fn disk_free_bytes(path: &Path) -> u64 {
    let probe = if path.exists() { path } else { Path::new("/") };
    Command::new("/bin/df")
        .arg("-k")
        .arg(probe)
        .output()
        .ok()
        .and_then(|o| parse_df_k(&String::from_utf8_lossy(&o.stdout), probe))
        .unwrap_or(0)
}

/// Three `Command::output()` calls — `sw_vers`, `xcode-select` and `df` — so the whole body goes
/// on a blocking thread (CLAUDE.md §4.3). The Dashboard asks for this on every visit.
#[tauri::command]
pub async fn system_info(app: AppHandle, state: State<'_, AppState>) -> AppResult<SystemInfo> {
    let root = state.runtime().ok().map(|rt| rt.paths.root().to_path_buf());
    let probe = root
        .clone()
        .unwrap_or_else(|| PathBuf::from("/Applications"));
    let arch = std::env::consts::ARCH.to_string();
    let app_version = app.package_info().version.to_string();
    blocking(move || {
        Ok(SystemInfo {
            os_version: sw_vers(),
            arch,
            clt_installed: clt_installed(),
            disk_free_bytes: disk_free_bytes(&probe),
            root_path: root.map(|r| r.display().to_string()),
            app_version,
        })
    })
    .await
}

#[tauri::command]
pub async fn system_open_url(app: AppHandle, url: String) -> AppResult<()> {
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err(AppError::invalid(msg!(
            "Yalnızca http(s) adresleri açılabilir",
            "Only http(s) addresses can be opened"
        )));
    }
    app.opener().open_url(url, None::<&str>).map_err(|e| {
        AppError::internal(msg!("Adres açılamadı", "The address could not be opened"))
            .details(e.to_string())
    })
}

/// How long `open` gets to hand the folder to Terminal; it returns as soon as the app has been
/// told, so this is a generous ceiling, not a wait for the window.
const OPEN_TIMEOUT: Duration = Duration::from_secs(10);

/// Opens Terminal in `path`. Testable half: the caller supplies the runner, so no test ever
/// launches a real Terminal window.
///
/// The path is canonicalised (which also resolves any symlink) and must be an existing
/// directory before anything runs, and it travels as **one** argument vector element — there is
/// no shell anywhere in this path, so a folder name with a space, a quote or a `;` is just a
/// folder name (Global Constraints: never build a command by string concatenation).
pub(crate) fn open_terminal_blocking(runner: &dyn CommandRunner, path: &str) -> AppResult<()> {
    let folder = std::fs::canonicalize(path)
        .ok()
        .filter(|p| p.is_dir())
        .ok_or_else(|| {
            AppError::invalid(msg!("Klasör bulunamadı", "Folder not found")).hint(msg!(
                "Klasör taşınmış ya da silinmiş olabilir; Siteler ekranından yolunu güncelle",
                "The folder may have been moved or deleted; update its path on the Sites page"
            ))
        })?;
    let out = runner.run(
        "/usr/bin/open",
        &[
            "-a".to_string(),
            "Terminal".to_string(),
            folder.display().to_string(),
        ],
        None,
        OPEN_TIMEOUT,
    )?;
    if out.success() {
        return Ok(());
    }
    Err(AppError::new(
        ErrorKind::ProcessFailed,
        msg!("Terminal açılamadı", "Terminal could not be opened"),
    )
    .hint(msg!(
        "Terminal uygulamasının kurulu olduğundan emin ol",
        "Make sure the Terminal app is installed"
    ))
    .details(out.stderr))
}

/// Resolves a **site id** to the folder Terminal is opened in. The webview never hands a path
/// over: it names a site, and the path comes from `sites.json` — the same confinement `logs_read`
/// uses, and the reason a forged or stale value simply matches nothing. An unparseable site list
/// propagates its own `ConfigInvalid` rather than being read as "no such site".
pub(crate) fn open_site_terminal_blocking(
    paths: &Paths,
    runner: &dyn CommandRunner,
    id: &str,
) -> AppResult<()> {
    let sites = crate::sites::store::load(paths)?;
    let site = crate::sites::store::find(&sites, id).ok_or_else(|| {
        AppError::not_found(msg!("Site bulunamadı: {id}", "Site not found: {id}")).hint(msg!(
            "Site silinmiş olabilir; Siteler ekranını yenile",
            "The site may have been removed; refresh the Sites page"
        ))
    })?;
    open_terminal_blocking(runner, &site.path.display().to_string())
}

#[tauri::command]
pub async fn system_open_terminal(state: State<'_, AppState>, id: String) -> AppResult<()> {
    let runner = state.runner.clone();
    let paths = state.runtime()?.paths.clone();
    blocking(move || open_site_terminal_blocking(&paths, runner.as_ref(), &id)).await
}

#[tauri::command]
pub async fn system_reveal(app: AppHandle, path: String) -> AppResult<()> {
    app.opener().reveal_item_in_dir(path).map_err(|e| {
        AppError::internal(msg!(
            "Finder'da gösterilemedi",
            "It could not be shown in Finder"
        ))
        .details(e.to_string())
    })
}

#[cfg(test)]
#[path = "system_tests.rs"]
mod tests;
