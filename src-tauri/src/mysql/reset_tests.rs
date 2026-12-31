use super::*;
use crate::core::paths::Paths;
use std::time::Instant;

/// Fake `mysql`: records argv and stdin SQL, always succeeds (stands in for the init file
/// having already applied the new password by the time anything can query it). Fake
/// `mysqladmin`: `shutdown` touches <dir>/shutdown. Fake `mysqld`: creates the socket from
/// its defaults file, records argv, loops until <dir>/shutdown exists.
pub(super) fn fake_bins(dir: &std::path::Path) -> MysqlBins {
    let mysql = dir.join("mysql");
    std::fs::write(&mysql, "#!/bin/sh\necho \"$@\" >> \"$(dirname \"$0\")/mysql-argv.txt\"\nsql=$(cat)\nprintf '%s\\n---\\n' \"$sql\" >> \"$(dirname \"$0\")/mysql-sql.txt\"\nexit 0\n").unwrap();
    let mysqladmin = dir.join("mysqladmin");
    std::fs::write(&mysqladmin, "#!/bin/sh\necho \"$@\" >> \"$(dirname \"$0\")/admin-argv.txt\"\nfor a in \"$@\"; do case \"$a\" in shutdown) touch \"$(dirname \"$0\")/shutdown\"; exit 0;; esac; done\nexit 0\n").unwrap();
    let mysqld = dir.join("mysqld");
    std::fs::write(&mysqld, "#!/bin/sh\necho \"$@\" >> \"$(dirname \"$0\")/mysqld-argv.txt\"\ncnf=\"\"\nfor a in \"$@\"; do case \"$a\" in --defaults-file=*) cnf=\"${a#--defaults-file=}\";; esac; done\nsock=$(sed -n 's/^socket *= *//p' \"$cnf\" | head -1)\nmkdir -p \"$(dirname \"$sock\")\"; : > \"$sock\"\nwhile [ ! -f \"$(dirname \"$0\")/shutdown\" ]; do cp \"$(dirname \"$0\")/run/mysql-reset.pid\" \"$(dirname \"$0\")/reset-pid-seen.txt\" 2>/dev/null; sleep 0.1; done\nrm -f \"$sock\"\nexit 0\n").unwrap();
    for b in [&mysql, &mysqladmin, &mysqld] {
        crate::core::fsx::set_mode(b, 0o755).unwrap();
    }
    MysqlBins {
        mysql,
        mysqladmin,
        mysqld,
    }
}

pub(super) fn root() -> (tempfile::TempDir, Paths, MysqlBins) {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    std::fs::create_dir_all(paths.mysql_config_dir("8.4")).unwrap();
    std::fs::write(
        paths.mysql_cnf("8.4"),
        format!(
            "[mysqld]\nsocket = {}\nport = 3306\n",
            paths.mysql_sock().display()
        ),
    )
    .unwrap();
    let bins = fake_bins(tmp.path());
    (tmp, paths, bins)
}

#[test]
fn reset_root_password_runs_a_one_shot_server_with_an_init_file_and_shuts_it_down() {
    let (tmp, paths, bins) = root();
    reset_root_password(&bins, &paths, "8.4", "fresh").unwrap();
    let argv = std::fs::read_to_string(tmp.path().join("mysqld-argv.txt")).unwrap();
    assert!(argv.contains(&format!(
        "--defaults-file={}",
        paths.mysql_cnf("8.4").display()
    )));
    assert!(argv.contains(&format!(
        "--log-error={}",
        paths.mysql_log_dir().join("reset.log").display()
    )));
    assert!(argv.contains("--init-file=") && argv.contains("--skip-networking"));
    assert!(!argv.contains("fresh"));
    let mysql_sql = std::fs::read_to_string(tmp.path().join("mysql-sql.txt")).unwrap();
    assert!(
        mysql_sql.contains("SELECT 1"),
        "the readiness gate must be an authenticated query, not just a ping"
    );
    let admin = std::fs::read_to_string(tmp.path().join("admin-argv.txt")).unwrap();
    assert!(admin.contains("shutdown"));
    assert!(!paths.mysql_sock().exists(), "the one-shot server exited");
    let leftovers: Vec<_> = std::fs::read_dir(paths.mysql_tmp_dir())
        .map(|d| d.flatten().collect())
        .unwrap_or_default();
    assert!(
        leftovers.is_empty(),
        "init file and client defaults removed: {leftovers:?}"
    );
}

#[test]
fn reset_root_password_fails_fast_when_mysqld_exits_immediately() {
    let (tmp, paths, mut bins) = root();
    // Simulates a locked/corrupt datadir: mysqld logs an error and dies before ever
    // creating a socket. Without try_wait() inside the poll loop this would stall for the
    // full 60s readiness timeout instead of failing within one poll interval.
    let mysqld = tmp.path().join("mysqld");
    std::fs::write(
        &mysqld,
        "#!/bin/sh\necho 'mysqld: [ERROR] Unable to lock ./ibdata1, error: 11' >&2\nexit 1\n",
    )
    .unwrap();
    crate::core::fsx::set_mode(&mysqld, 0o755).unwrap();
    bins.mysqld = mysqld;

    let started = Instant::now();
    let err = reset_root_password(&bins, &paths, "8.4", "fresh").unwrap_err();
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "must fail fast, not wait out the 60s readiness timeout: took {:?}",
        started.elapsed()
    );
    // Task 5 parked item 2: a server that exited early is a ProcessFailed, not a Timeout.
    assert_eq!(err.kind, ErrorKind::ProcessFailed);
    assert!(err.details.unwrap().contains("Unable to lock"));
    let leftovers: Vec<_> = std::fs::read_dir(paths.mysql_tmp_dir())
        .map(|d| d.flatten().collect())
        .unwrap_or_default();
    assert!(
        leftovers.is_empty(),
        "scratch dir removed even on failure: {leftovers:?}"
    );
}

/// Item 8: the one-shot lives under `run/mysql-reset.pid` so the next boot's orphan sweep
/// can find it. Anything that crashes between the spawn and the shutdown leaves a server
/// holding the datadir; the pid file is what makes that visible.
#[test]
fn the_one_shot_writes_and_removes_its_pid_file() {
    let (tmp, paths, bins) = root();
    let pid_file = paths.run().join("mysql-reset.pid");

    reset_root_password(&bins, &paths, "8.4", "freshpw").unwrap();

    let seen = std::fs::read_to_string(tmp.path().join("reset-pid-seen.txt"))
        .expect("the one-shot saw its own pid file while it was running");
    assert!(
        seen.trim().parse::<u32>().is_ok(),
        "pid file holds a pid: {seen:?}"
    );
    assert!(!pid_file.exists(), "and it is gone once the reset ended");
}

#[test]
fn a_reset_that_fails_mid_way_still_removes_the_pid_file() {
    let (tmp, paths, mut bins) = root();
    let mysqld = tmp.path().join("mysqld-dies");
    std::fs::write(
        &mysqld,
        "#!/bin/sh\necho 'mysqld: [ERROR] Unable to lock ./ibdata1, error: 11' >&2\nexit 1\n",
    )
    .unwrap();
    crate::core::fsx::set_mode(&mysqld, 0o755).unwrap();
    bins.mysqld = mysqld;

    reset_root_password(&bins, &paths, "8.4", "freshpw").unwrap_err();

    assert!(
        !paths.run().join("mysql-reset.pid").exists(),
        "a failed reset must not leave its pid file behind"
    );
}

/// Item 8: a reset starts a second `mysqld` on the datadir the supervised one already
/// holds. `commands::mysql` checks the supervisor before it gets here, but this is the
/// datadir's own guard — it answers from `my.cnf`'s `pid-file`, which is what mysqld
/// itself writes.
#[test]
fn the_reset_refuses_while_mysql_is_running() {
    let (tmp, paths, bins) = root();
    // Our own pid: alive by definition, and never signalled by this code path.
    crate::process::pidfile::write_pid(&paths.mysql_pid(), std::process::id()).unwrap();

    let err = reset_root_password(&bins, &paths, "8.4", "freshpw").unwrap_err();

    assert_eq!(err.kind, ErrorKind::Conflict);
    assert_eq!(err.message, "Önce MySQL servisini durdur");
    assert!(
        !tmp.path().join("mysqld-argv.txt").exists(),
        "no one-shot may be spawned while a server holds the datadir"
    );

    // A stale pid file (a crashed server) is not a reason to refuse.
    std::fs::write(paths.mysql_pid(), "999999999\n").unwrap();
    reset_root_password(&bins, &paths, "8.4", "freshpw").unwrap();
}

// Review Important #1: `mysqladmin shutdown` only returns once the server has finished
// shutting down. Unbounded, it blocks while BOTH `sites_ops` and the supervisor's `ops`
// lock are held — every service, site, DNS and doctor command in the app waits behind it,
// and the only way out is killing StackPort, which leaves a live mysqld on the datadir.
#[test]
fn a_hung_shutdown_does_not_hang_the_reset() {
    use crate::process::cmd::fake::FakeRunner;
    let (tmp, _paths, bins) = root();
    let defaults = tmp.path().join("client.cnf");
    let fake = FakeRunner::new(vec![Err(AppError::new(
        ErrorKind::Timeout,
        "mysqladmin zamanında yanıt vermedi",
    ))]);

    // Returns rather than propagating: the caller's `wait_for_exit`/`force_stop` fallback
    // is what actually gets rid of the server.
    shutdown_one_shot(&fake, &bins.mysqladmin, &defaults, RESET_EXIT_TIMEOUT);

    let calls = fake.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].program, bins.mysqladmin.display().to_string());
    assert_eq!(
        calls[0].args,
        vec![
            format!("--defaults-file={}", defaults.display()),
            "--no-login-paths".to_string(),
            "shutdown".to_string(),
        ]
    );
    assert_eq!(RESET_EXIT_TIMEOUT, Duration::from_secs(60));
}

/// The other half of the same fix, through the real runner: the deadline is enforced by
/// `SystemRunner`, so a `mysqladmin` that never returns is killed instead of waited on.
#[test]
fn the_shutdown_call_is_killed_at_its_deadline() {
    let (tmp, _paths, _bins) = root();
    let mysqladmin = tmp.path().join("mysqladmin-hangs");
    std::fs::write(
        &mysqladmin,
        "#!/bin/sh
sleep 30
",
    )
    .unwrap();
    crate::core::fsx::set_mode(&mysqladmin, 0o755).unwrap();
    let defaults = tmp.path().join("client.cnf");
    std::fs::write(&defaults, "[client]\n").unwrap();

    let started = Instant::now();
    shutdown_one_shot(
        &crate::process::cmd::SystemRunner,
        &mysqladmin,
        &defaults,
        Duration::from_millis(300),
    );
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "took {:?}",
        started.elapsed()
    );
}
