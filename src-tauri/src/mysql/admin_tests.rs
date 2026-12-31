use super::*;
use crate::core::paths::Paths;

/// Fake `mysql`: records argv, copies the `--defaults-file` it was given (and its mode) so
/// the test can inspect them, and records the SQL from stdin; answers the databases query
/// with rows; fails when the SQL contains FAIL. Fake `mysqladmin`: `ping` → "mysqld is
/// alive", `shutdown` → touches <dir>/shutdown.
pub(super) fn fake_bins(dir: &std::path::Path) -> MysqlBins {
    let mysql = dir.join("mysql");
    std::fs::write(&mysql, "#!/bin/sh\necho \"$@\" >> \"$(dirname \"$0\")/mysql-argv.txt\"\ncnf=\"\"\nfor a in \"$@\"; do case \"$a\" in --defaults-file=*) cnf=\"${a#--defaults-file=}\";; esac; done\nif [ -n \"$cnf\" ]; then cp \"$cnf\" \"$(dirname \"$0\")/defaults-seen.cnf\"; stat -f %Lp \"$cnf\" > \"$(dirname \"$0\")/defaults-mode.txt\"; fi\nsql=$(cat)\nprintf '%s\\n---\\n' \"$sql\" >> \"$(dirname \"$0\")/mysql-sql.txt\"\ncase \"$sql\" in *FAIL*) echo 'ERROR 1045 (28000): Access denied for user' >&2; exit 1;; esac\ncase \"$sql\" in *information_schema.schemata*) printf 'acmestore\\t12.5\\ninformation_schema\\t0\\nmysql\\t2.1\\nperformance_schema\\t0\\nsys\\t0\\n';; esac\nexit 0\n").unwrap();
    let mysqladmin = dir.join("mysqladmin");
    std::fs::write(&mysqladmin, "#!/bin/sh\necho \"$@\" >> \"$(dirname \"$0\")/admin-argv.txt\"\nfor a in \"$@\"; do case \"$a\" in ping) echo 'mysqld is alive'; exit 0;; shutdown) touch \"$(dirname \"$0\")/shutdown\"; exit 0;; esac; done\nexit 0\n").unwrap();
    let mysqld = dir.join("mysqld");
    std::fs::write(&mysqld, "#!/bin/sh\necho \"$@\" >> \"$(dirname \"$0\")/mysqld-argv.txt\"\ncnf=\"\"\nfor a in \"$@\"; do case \"$a\" in --defaults-file=*) cnf=\"${a#--defaults-file=}\";; esac; done\nsock=$(sed -n 's/^socket *= *//p' \"$cnf\" | head -1)\nmkdir -p \"$(dirname \"$sock\")\"; : > \"$sock\"\nwhile [ ! -f \"$(dirname \"$0\")/shutdown\" ]; do sleep 0.1; done\nrm -f \"$sock\"\nexit 0\n").unwrap();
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
fn names_and_system_schemas() {
    assert!(valid_db_name("acmestore") && valid_db_name("a_1") && valid_db_name(&"x".repeat(64)));
    assert!(
        !valid_db_name("")
            && !valid_db_name("a-b")
            && !valid_db_name("a b")
            && !valid_db_name(&"x".repeat(65))
            && !valid_db_name("a;drop")
    );
    assert!(
        is_system_db("mysql")
            && is_system_db("sys")
            && is_system_db("information_schema")
            && is_system_db("performance_schema")
    );
    assert!(!is_system_db("acmestore"));
    assert_eq!(escape_sql_literal("it's \\ tricky"), "it\\'s \\\\ tricky");
}

#[test]
fn bins_for_joins_the_installed_path() {
    let bins = bins_for(Path::new("/opt/mysql/8.4.11"));
    assert_eq!(bins.mysql, PathBuf::from("/opt/mysql/8.4.11/bin/mysql"));
    assert_eq!(
        bins.mysqladmin,
        PathBuf::from("/opt/mysql/8.4.11/bin/mysqladmin")
    );
    assert_eq!(bins.mysqld, PathBuf::from("/opt/mysql/8.4.11/bin/mysqld"));
}

#[test]
fn ping_reports_the_servers_reachability() {
    let (tmp, paths, bins) = root();
    assert!(ping(&bins, &paths, "8.4", "whatever"));
    let missing = MysqlBins {
        mysql: bins.mysql.clone(),
        mysqladmin: tmp.path().join("no-such-binary"),
        mysqld: bins.mysqld.clone(),
    };
    assert!(!ping(&missing, &paths, "8.4", "whatever"));
}

#[test]
fn env_snippet_and_datadir_size() {
    assert_eq!(
        env_snippet(3306, ""),
        "DB_CONNECTION=mysql\nDB_HOST=127.0.0.1\nDB_PORT=3306\nDB_DATABASE=laravel\nDB_USERNAME=root\nDB_PASSWORD=\n"
    );
    assert!(
        env_snippet(3307, "s3cret").contains("DB_PORT=3307\n")
            && env_snippet(3307, "s3cret").ends_with("DB_PASSWORD=s3cret\n")
    );
    let (_tmp, paths, _bins) = root();
    std::fs::create_dir_all(paths.mysql_data_dir("8.4").join("db")).unwrap();
    std::fs::write(
        paths.mysql_data_dir("8.4").join("db/t.ibd"),
        vec![0u8; 1500],
    )
    .unwrap();
    std::fs::write(paths.mysql_data_dir("8.4").join("ibdata1"), vec![0u8; 500]).unwrap();
    assert_eq!(datadir_size(&paths, "8.4"), 2000);
    assert_eq!(datadir_size(&paths, "9.9"), 0);
}

#[test]
fn datadir_size_does_not_follow_symlinks() {
    let (_tmp, paths, _bins) = root();
    let real_dir = paths.mysql_data_dir("8.4");
    std::fs::create_dir_all(&real_dir).unwrap();
    std::fs::write(real_dir.join("ibdata1"), vec![0u8; 100]).unwrap();
    // A symlink back to the datadir itself would infinite-loop if `dir_size` followed it.
    std::os::unix::fs::symlink(&real_dir, real_dir.join("self-link")).unwrap();
    assert_eq!(datadir_size(&paths, "8.4"), 100);
}

// Item 1: `socket_and_port` used to hand-parse the file with `section_range`/`lookup`, which
// reads neither a quoted value nor a second `[mysqld]` group. It goes through `option_value`
// now, so it sees exactly what mysqld itself would.
#[test]
fn socket_and_port_reads_through_option_value() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    std::fs::create_dir_all(paths.mysql_config_dir("8.4")).unwrap();
    std::fs::write(
        paths.mysql_cnf("8.4"),
        "[mysqld]\nsocket = \"/tmp/x with space.sock\"\nport = 3306\n\n[mysqld]\nport = 3399\n",
    )
    .unwrap();

    let (socket, port) = socket_and_port(&paths, "8.4");

    assert_eq!(socket, PathBuf::from("/tmp/x with space.sock"));
    assert_eq!(port, 3399, "the last assignment is the one mysqld uses");
    // No file at all: the layout defaults.
    let (socket, port) = socket_and_port(&paths, "9.9");
    assert_eq!((socket, port), (paths.mysql_sock(), 3306));
}

// Item 3: `mysqld --validate-config` goes through the same seam, so the save pipeline's own
// client call is bounded too — and the test can assert the argv instead of the filesystem.
#[test]
fn validate_config_runs_through_the_injected_runner() {
    use crate::process::cmd::fake::{ok, FakeRunner};
    let fake = FakeRunner::new(vec![ok("")]);
    let mysqld = std::path::Path::new("/svc/mysql/8.4.11/bin/mysqld");
    let cnf = std::path::Path::new("/cfg/my.cnf");

    crate::mysql::validate::validate_config(&fake, mysqld, cnf).unwrap();

    let calls = fake.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].program, mysqld.display().to_string());
    assert_eq!(
        calls[0].args,
        vec![
            "--defaults-file=/cfg/my.cnf".to_string(),
            "--validate-config".to_string()
        ]
    );
    assert!(calls[0].stdin.is_none());
}

// Item 4: `series` is a path component of `config/mysql/<series>` and `data/mysql/<series>`.
#[test]
fn a_bad_series_never_reaches_a_client_call() {
    use crate::process::cmd::fake::FakeRunner;
    let (_tmp, paths, bins) = root();
    let fake = FakeRunner::new(Vec::new());
    for bad in ["../8.4", "8.4/../x", "8 4", ""] {
        let err = run_sql_with(&fake, &bins, &paths, bad, "", "SELECT 1;").unwrap_err();
        assert_eq!(err.kind, ErrorKind::InvalidInput, "{bad}");
        assert_eq!(err.message, format!("Geçersiz MySQL sürümü: {bad}"));
    }
    assert!(fake.calls().is_empty(), "nothing was ever run");
    assert_eq!(datadir_size(&paths, "../8.4"), 0);
}

// Review Minor #6: `mysql`/`mysqladmin` read `~/.mylogin.cnf` in *addition* to
// `--defaults-file` unless told not to, and `process::cmd::SystemRunner` passes `HOME` through.
// On a machine where the user once ran `mysql_config_editor set`, a `[client]` login path would
// inject a user/password/socket into StackPort's own calls.
#[test]
fn no_client_call_reads_a_login_path() {
    use crate::process::cmd::fake::{ok, FakeRunner};
    let (_tmp, paths, bins) = root();

    let fake = FakeRunner::new(vec![ok(""), ok("mysqld is alive")]);
    run_sql_with(&fake, &bins, &paths, "8.4", "", "SELECT 1;").unwrap();
    assert!(ping_with(&fake, &bins, &paths, "8.4", ""));

    for call in fake.calls() {
        assert!(
            call.args.iter().any(|a| a == "--no-login-paths"),
            "{:?} must refuse ~/.mylogin.cnf",
            call.args
        );
    }
}
