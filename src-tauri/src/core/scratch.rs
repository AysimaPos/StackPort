//! Leftover scratch directories from the config editors' validation passes.
use super::paths::Paths;

/// Removes the validation scratch roots (`tmp/nginx/validate` and `tmp/php/<series>/validate`),
/// then everything under `tmp/mysql/` (see [`sweep_mysql_tmp`]), then all of `tmp/privileged/`.
///
/// `nginx/editing.rs` and `php/editing.rs` each render a candidate into a uniquely named
/// directory under `.../validate/` and remove it again when they are done — but a crash, a kill
/// or a power cut in between leaves one behind, and nothing else ever collects them. The same is
/// true of `privileged/runner.rs`'s per-call scratch directories, which hold a root-executed
/// script for the length of one admin prompt. Called once at boot, before anything starts writing
/// new ones. Best effort: a directory we cannot remove (in use, or unreadable) is logged at debug
/// and skipped, never surfaced to the user.
pub fn sweep_validate_dirs(paths: &Paths) {
    let mut roots = vec![paths.nginx_tmp_dir().join("validate")];
    match std::fs::read_dir(paths.tmp().join("php")) {
        Ok(entries) => roots.extend(
            entries
                .flatten()
                .map(|e| e.path().join("validate"))
                .filter(|p| p.is_dir()),
        ),
        Err(e) => log::debug!("no php scratch dirs to sweep: {e}"),
    }
    for root in roots {
        if !root.exists() {
            continue;
        }
        match std::fs::remove_dir_all(&root) {
            Ok(()) => log::debug!("swept validation scratch dir {}", root.display()),
            Err(e) => log::debug!("could not sweep {}: {e}", root.display()),
        }
    }
    sweep_mysql_tmp(paths);
    let privileged = paths.privileged_tmp_dir();
    if privileged.exists() {
        match std::fs::remove_dir_all(&privileged) {
            Ok(()) => log::debug!("swept privileged scratch dir {}", privileged.display()),
            Err(e) => log::debug!("could not sweep {}: {e}", privileged.display()),
        }
    }
}

/// [`sweep_validate_dirs`] on a blocking thread.
///
/// Triage row 57: the sweep is a `read_dir` plus up to four `remove_dir_all` walks, and its one
/// caller is `commands::services::boot_services` — an async task the rest of the boot sequence is
/// waiting on. A join failure is logged and swallowed: a sweep that did not run is a directory
/// that stays a little larger, never a reason to hold up the boot.
pub async fn sweep_validate_dirs_off_runtime(paths: &Paths) {
    let paths = paths.clone();
    if let Err(e) = tokio::task::spawn_blocking(move || sweep_validate_dirs(&paths)).await {
        log::warn!("the validation scratch sweep did not finish: {e}");
    }
}

/// Clears every entry directly under `tmp/mysql/` — not just a `validate` subdirectory.
///
/// Unlike nginx's `client_body` or php-fpm's `session` directories, nothing under `tmp/mysql/`
/// is meant to outlive the single command that created it: `mysql::editing`'s candidate my.cnf
/// files, and — more sensitively — `mysql::admin`'s per-call `[client]` defaults files and
/// `--init-file` reset scripts, which hold the root password in plain text (mode `0600`, removed
/// on drop) for the duration of one command. A crash mid-call leaves one of these behind with a
/// live password in it, and this runs from `boot_services` before any command is expected to be
/// in flight, so the whole tree is safe to clear rather than just a `validate` subdirectory.
fn sweep_mysql_tmp(paths: &Paths) {
    let dir = paths.mysql_tmp_dir();
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(e) => {
            log::debug!("no mysql scratch dir to sweep: {e}");
            return;
        }
    };
    for entry in entries.flatten() {
        let path = entry.path();
        // `symlink_metadata` never follows the entry itself — mirrors `mysql/admin.rs`'s
        // `dir_size`. A directory symlink is unlinked as the link it is (`remove_file`, i.e.
        // `unlink`), never recursed into: `remove_dir_all` on one could otherwise walk (and
        // delete) whatever it actually points at, which might sit well outside `tmp/mysql/`.
        let result = match std::fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(&path),
            Ok(_) => std::fs::remove_file(&path),
            Err(e) => Err(e),
        };
        match result {
            Ok(()) => log::debug!("swept mysql scratch entry {}", path.display()),
            Err(e) => log::debug!("could not sweep {}: {e}", path.display()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sweeps_validation_scratch_dirs_and_leaves_the_rest_of_tmp_alone() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::new(tmp.path().join("root"));
        paths.ensure_layout().unwrap();
        let nginx_scratch = paths.nginx_tmp_dir().join("validate").join("abc");
        let php_scratch = paths.php_tmp_dir("8.4").join("validate").join("def");
        std::fs::create_dir_all(&nginx_scratch).unwrap();
        std::fs::create_dir_all(&php_scratch).unwrap();
        std::fs::write(nginx_scratch.join("nginx.conf"), "worker_processes 2;").unwrap();
        std::fs::write(php_scratch.join("php.ini"), "memory_limit = 1G").unwrap();
        // Everything else under tmp/ belongs to running services and must survive.
        let client_body = paths.nginx_tmp_dir().join("client_body");
        std::fs::create_dir_all(&client_body).unwrap();
        let session = paths.php_tmp_dir("8.4").join("session");
        std::fs::create_dir_all(&session).unwrap();
        std::fs::write(session.join("sess_abc"), "x").unwrap();

        sweep_validate_dirs(&paths);

        assert!(!paths.nginx_tmp_dir().join("validate").exists());
        assert!(!paths.php_tmp_dir("8.4").join("validate").exists());
        assert!(client_body.is_dir());
        assert!(session.join("sess_abc").is_file());
        assert!(paths.tmp().is_dir());
    }

    /// `privileged/runner.rs` writes a root-executed script into a per-call scratch dir under
    /// `tmp/privileged/` for the length of one admin prompt. A crash or a kill between the write
    /// and the cleanup leaves it behind, and — like the mysql `[client]` defaults files — nothing
    /// else ever collects it, so the whole tree is cleared at boot rather than kept around.
    #[test]
    fn sweeps_leftover_privileged_scratch_dirs() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::new(tmp.path().join("root"));
        paths.ensure_layout().unwrap();
        let leftover = paths.privileged_tmp_dir().join("abc").join("resolver.sh");
        std::fs::create_dir_all(leftover.parent().unwrap()).unwrap();
        std::fs::write(&leftover, "#!/bin/sh\n").unwrap();

        sweep_validate_dirs(&paths);

        assert!(!leftover.exists());
    }

    /// Unlike nginx/php, `tmp/mysql/` has no "keep across boot" subdirectory: a validation
    /// candidate and a leftover per-call `[client]` defaults file (which would otherwise carry
    /// the root password in plain text) must both be gone, and the empty `tmp/mysql/` root
    /// itself must survive so the next command can create fresh scratch dirs under it.
    #[test]
    fn sweeps_the_entire_mysql_tmp_tree_including_leftover_client_defaults() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::new(tmp.path().join("root"));
        paths.ensure_layout().unwrap();
        let mysql_validate = paths.mysql_tmp_dir().join("validate").join("abc");
        std::fs::create_dir_all(&mysql_validate).unwrap();
        std::fs::write(mysql_validate.join("my.cnf"), "[mysqld]\n").unwrap();
        // A `ClientDefaults`-style leftover: a per-call scratch dir with the root password in
        // plain text, left behind by a crash mid-command.
        let client_defaults = paths
            .mysql_tmp_dir()
            .join("11111111-1111-1111-1111-111111111111");
        std::fs::create_dir_all(&client_defaults).unwrap();
        std::fs::write(
            client_defaults.join("client.cnf"),
            "[client]\npassword = \"s3cret\"\n",
        )
        .unwrap();
        // A stray file directly under tmp/mysql/ (not just directories) must go too.
        std::fs::write(paths.mysql_tmp_dir().join("stray.txt"), "x").unwrap();

        sweep_validate_dirs(&paths);

        assert!(!mysql_validate.exists());
        assert!(
            !client_defaults.exists(),
            "leftover client defaults (plaintext password) must be swept"
        );
        assert!(!paths.mysql_tmp_dir().join("stray.txt").exists());
        assert!(
            paths.mysql_tmp_dir().is_dir(),
            "the mysql tmp root itself is kept, just emptied"
        );
    }

    /// A symlinked directory inside `tmp/mysql/` (however it got there) must be removed as the
    /// link it is, never walked into: `remove_dir_all` on a directory symlink could otherwise
    /// delete whatever it points at, which might sit well outside `tmp/mysql/`.
    #[test]
    fn a_symlinked_directory_under_mysql_tmp_is_unlinked_not_walked_into() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::new(tmp.path().join("root"));
        paths.ensure_layout().unwrap();
        let outside = tmp.path().join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        let canary = outside.join("canary.txt");
        std::fs::write(&canary, "keep me").unwrap();
        std::fs::create_dir_all(paths.mysql_tmp_dir()).unwrap();
        let link = paths.mysql_tmp_dir().join("linked");
        std::os::unix::fs::symlink(&outside, &link).unwrap();

        sweep_validate_dirs(&paths);

        assert!(
            std::fs::symlink_metadata(&link).is_err(),
            "the symlink itself must be gone"
        );
        assert!(
            canary.exists(),
            "must not have followed the symlink into `outside`"
        );
    }

    /// Triage row 57: the sweep is `read_dir` + `remove_dir_all` over four trees and it runs from
    /// `boot_services`, an async task. The blocking half gets its own thread instead of stalling
    /// the runtime that everything else on the boot path is waiting on.
    #[tokio::test]
    async fn the_validate_dir_sweep_runs_off_the_async_runtime() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::new(tmp.path().join("root"));
        paths.ensure_layout().unwrap();
        let leftover = paths.nginx_tmp_dir().join("validate").join("abc");
        std::fs::create_dir_all(&leftover).unwrap();

        sweep_validate_dirs_off_runtime(&paths).await;

        assert!(!paths.nginx_tmp_dir().join("validate").exists());
    }

    #[test]
    fn sweeping_a_root_without_a_tmp_dir_is_a_no_op() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::new(tmp.path().join("never-created"));
        sweep_validate_dirs(&paths);
        assert!(!paths.tmp().exists());
    }
}
