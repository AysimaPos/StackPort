//! The two StackPort-managed MySQL socket keys inside a user's `php.ini` (attached from
//! `php/ini.rs`; tests live in `php/ini_tests.rs`).
use std::os::unix::fs::PermissionsExt;

use crate::core::errors::AppResult;
use crate::core::fsx;
use crate::core::kvfile;
use crate::core::paths::Paths;
use crate::core::text::Pair;

/// The two php.ini keys StackPort owns so `DB_HOST=localhost` reaches MySQL over its Unix
/// socket instead of failing with "No such file or directory" (review I5). The template
/// (`php.ini.j2:47-52`) already renders them into a fresh install; this keeps them correct in
/// an **existing** `php.ini` the same way `mysql::cnf::sync_managed_paths` keeps `my.cnf`'s
/// managed path keys correct (spec §4.7, "Plan 03 kararı").
const MANAGED_SOCKET_KEYS: [&str; 2] = ["mysqli.default_socket", "pdo_mysql.default_socket"];

pub(crate) const SOCKET_SYNC_COMMENT: Pair = Pair(
    "; StackPort: MySQL soket yolu (DB_HOST=localhost için)",
    "; StackPort: MySQL socket path (for DB_HOST=localhost)",
);

const SOCKET_BACKUP_KEEP: usize = 5;

/// `(the line without its ending, the ending itself — "\r\n", "\n", or "" for a final line with
/// no trailing newline)`.
fn split_terminator(line: &str) -> (&str, &str) {
    if let Some(s) = line.strip_suffix("\r\n") {
        (s, "\r\n")
    } else if let Some(s) = line.strip_suffix('\n') {
        (s, "\n")
    } else {
        (line, "")
    }
}

/// Rewrites [`MANAGED_SOCKET_KEYS`] in place inside the **live** `php.ini` of `series` when a
/// key is present and active but stale (every occurrence — PHP takes the last); appends
/// whichever keys are absent or only present commented-out, under one comment, at the
/// end of the file or in front of the first `[PATH=…]`/`[HOST=…]` section. Every other byte — other
/// keys, comments, order, section headers, CRLF vs LF, a missing trailing newline — is left
/// exactly as found: the file is walked with `split_inclusive('\n')` rather than `.lines()` so
/// line endings round-trip untouched (`.lines()` strips `\r`, and `apply_settings`'s
/// `.join("\n")` would normalize CRLF to LF across the whole file). The write is atomic and
/// keeps the file's existing permission bits. Idempotent: a second run changes nothing and
/// takes no backup. Returns whether the file changed; a missing live `php.ini` is not an error
/// — `ensure_php_config` is about to write a fresh one.
fn is_per_dir_section(line: &str) -> bool {
    let header = line.trim_start().to_ascii_uppercase();
    header.starts_with("[PATH=") || header.starts_with("[HOST=")
}

pub fn sync_managed_sockets(paths: &Paths, series: &str) -> AppResult<bool> {
    let ini_path = paths.php_config_dir(series).join("php.ini");
    if !ini_path.exists() {
        return Ok(false);
    }
    let text = fsx::read_string(&ini_path)?;
    let socket = paths.mysql_sock().display().to_string();

    let mut lines: Vec<String> = text.split_inclusive('\n').map(str::to_string).collect();
    let mut missing: Vec<&str> = Vec::new();
    let mut changed = false;

    for key in MANAGED_SOCKET_KEYS {
        // Every active occurrence, not just the first: PHP lets the LAST one win, so a stale
        // duplicate further down would silently undo the sync.
        let mut found = false;
        for line in lines.iter_mut().filter(|l| kvfile::is_active_key(l, key)) {
            found = true;
            let current = line
                .trim()
                .split_once('=')
                .map(|(_, v)| v.trim())
                .unwrap_or("");
            if current != socket {
                let (_, eol) = split_terminator(line);
                *line = format!("{key} = {socket}{eol}");
                changed = true;
            }
        }
        if !found {
            missing.push(key);
        }
    }

    if !missing.is_empty() {
        changed = true;
        let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
        let mut added = vec![format!("{SOCKET_SYNC_COMMENT}{eol}")];
        added.extend(missing.iter().map(|key| format!("{key} = {socket}{eol}")));
        // Keys below a `[PATH=…]` / `[HOST=…]` header only apply to that directory or host, so
        // the new lines go in front of the first such section; without one, at the end.
        match lines.iter().position(|l| is_per_dir_section(l)) {
            Some(at) => {
                lines.splice(at..at, added);
            }
            None => {
                if let Some(last) = lines.last_mut() {
                    if !last.ends_with('\n') {
                        last.push_str(eol);
                    }
                }
                lines.extend(added);
            }
        }
    }

    if !changed {
        return Ok(false);
    }

    let mode = std::fs::metadata(&ini_path)
        .map(|m| m.permissions().mode() & 0o777)
        .unwrap_or(0o600);
    let backups_dir = paths.backups().join("php").join(series);
    fsx::backup_file(&ini_path, &backups_dir, SOCKET_BACKUP_KEEP)?;
    fsx::write_atomic_with_mode(&ini_path, lines.concat().as_bytes(), mode)?;
    Ok(true)
}
