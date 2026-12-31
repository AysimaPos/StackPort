use super::*;
use crate::core::paths::Paths;
use std::path::Path;

#[test]
fn renders_the_spec_defaults_with_paths() {
    let paths = Paths::new("/Applications/StackPort");
    let cnf = render_my_cnf(
        &paths,
        "8.4",
        Path::new("/Applications/StackPort/services/mysql/8.4.11"),
        3306,
        &MysqlSettings::default(),
    )
    .unwrap();
    for line in [
        "basedir = /Applications/StackPort/services/mysql/8.4.11",
        "datadir = /Applications/StackPort/data/mysql/8.4",
        "socket = /Applications/StackPort/run/mysql.sock",
        "pid-file = /Applications/StackPort/run/mysql.pid",
        "log-error = /Applications/StackPort/logs/mysql/mysql-error.log",
        "port = 3306",
        "bind-address = 127.0.0.1",
        "mysqlx = OFF",
        "skip-name-resolve",
        "character-set-server = utf8mb4",
        "collation-server = utf8mb4_0900_ai_ci",
        "lower_case_table_names = 2",
        "innodb_buffer_pool_size = 256M",
        "innodb_redo_log_capacity = 64M",
        "innodb_flush_log_at_trx_commit = 2",
        "performance_schema = OFF",
        "max_connections = 50",
    ] {
        assert!(cnf.contains(line), "missing: {line}");
    }
    assert!(cnf.contains(
        "[client]\nuser = root\nsocket = /Applications/StackPort/run/mysql.sock\nport = 3306"
    ));
    assert_eq!(read_settings(&cnf, Some("8.4")), MysqlSettings::default());
}

#[test]
fn apply_settings_rewrites_managed_keys_and_both_ports() {
    let paths = Paths::new("/Applications/StackPort");
    let cnf = render_my_cnf(
        &paths,
        "8.4",
        Path::new("/b"),
        3306,
        &MysqlSettings::default(),
    )
    .unwrap();
    let user = cnf.replace(
        "max_connections = 50",
        "# my note\nmax_connections = 50\nwait_timeout = 600",
    );
    let s = MysqlSettings {
        innodb_buffer_pool_size: "1G".into(),
        max_connections: 200,
        innodb_flush_log_at_trx_commit: 1,
        performance_schema: true,
    };
    let out = apply_settings(&user, "8.4", 3307, &s);
    assert!(out.contains("innodb_buffer_pool_size = 1G") && out.contains("max_connections = 200"));
    assert!(
        out.contains("innodb_flush_log_at_trx_commit = 1")
            && out.contains("performance_schema = ON")
    );
    assert!(
        out.contains("# my note") && out.contains("wait_timeout = 600"),
        "user lines kept"
    );
    assert_eq!(
        out.matches("port = 3307").count(),
        2,
        "[mysqld] and [client] ports"
    );
    assert!(!out.contains("port = 3306"));
    assert_eq!(read_settings(&out, Some("8.4")), s);
}

#[test]
fn validate_enforces_ranges() {
    assert!(MysqlSettings::default().validate().is_ok());
    assert!(MysqlSettings {
        innodb_buffer_pool_size: "lots".into(),
        ..MysqlSettings::default()
    }
    .validate()
    .is_err());
    assert!(MysqlSettings {
        max_connections: 5,
        ..MysqlSettings::default()
    }
    .validate()
    .is_err());
    assert!(MysqlSettings {
        max_connections: 1001,
        ..MysqlSettings::default()
    }
    .validate()
    .is_err());
    assert!(MysqlSettings {
        innodb_flush_log_at_trx_commit: 3,
        ..MysqlSettings::default()
    }
    .validate()
    .is_err());
    assert!(MysqlSettings {
        innodb_buffer_pool_size: "512m".into(),
        max_connections: 10,
        innodb_flush_log_at_trx_commit: 0,
        ..MysqlSettings::default()
    }
    .validate()
    .is_ok());
}

#[test]
fn ensure_my_cnf_writes_default_always_and_the_live_file_once() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    ensure_my_cnf(&paths, "8.4", Path::new("/b"), 3306).unwrap();
    std::fs::write(paths.mysql_cnf("8.4"), "mine\n").unwrap();
    ensure_my_cnf(&paths, "8.4", Path::new("/b"), 3307).unwrap();
    assert_eq!(
        std::fs::read_to_string(paths.mysql_cnf("8.4")).unwrap(),
        "mine\n"
    );
    assert!(
        std::fs::read_to_string(paths.mysql_config_dir("8.4").join("my.cnf.default"))
            .unwrap()
            .contains("port = 3307")
    );
}

// Item 7 (spec §4.7 change): a local development server replicates nothing, and 30 days of
// binlogs on an SSD is pure cost.
#[test]
fn skip_log_bin_is_rendered_into_the_template() {
    let paths = Paths::new("/Applications/StackPort");
    let cnf = render_my_cnf(
        &paths,
        "8.4",
        Path::new("/Applications/StackPort/services/mysql/8.4.11"),
        3306,
        &MysqlSettings::default(),
    )
    .unwrap();
    assert!(cnf.contains("\nskip-log-bin\n"), "{cnf}");
    // …inside `[mysqld]`, not after the `[client]` header.
    let mysqld_group: Vec<&str> = cnf
        .lines()
        .skip_while(|l| l.trim() != "[mysqld]")
        .take_while(|l| l.trim() != "[client]")
        .collect();
    assert!(mysqld_group.contains(&"skip-log-bin"), "{cnf}");
}

// Item 4: a series is a path component (`config/mysql/<series>`), so a poisoned one must be
// refused before it can build a path at all.
#[test]
fn a_bad_series_is_refused_before_it_can_build_a_path() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    for bad in ["../8.4", "8.4/../../etc", "8 4", "", "8.4.11"] {
        let err = ensure_my_cnf(&paths, bad, Path::new("/b"), 3306).unwrap_err();
        assert_eq!(
            err.kind,
            crate::core::errors::ErrorKind::InvalidInput,
            "series {bad:?}"
        );
        assert_eq!(
            sync_port(&paths, bad, 3307).unwrap_err().kind,
            crate::core::errors::ErrorKind::InvalidInput
        );
        assert_eq!(
            sync_managed_paths(&paths, bad, Path::new("/b"))
                .unwrap_err()
                .kind,
            crate::core::errors::ErrorKind::InvalidInput
        );
    }
}

// Review Important #2: an option file StackPort cannot read whole is one it cannot lock, so a
// candidate that pulls in another file is refused outright rather than half-understood.
#[test]
fn save_cnf_refuses_a_candidate_with_an_include_directive() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    ensure_my_cnf(&paths, "8.4", Path::new("/b"), 3306).unwrap();
    let mysqld = tmp.path().join("mysqld");
    std::fs::write(
        &mysqld,
        "#!/bin/sh\necho ran >> \"$(dirname \"$0\")/ran.txt\"\nexit 0\n",
    )
    .unwrap();
    crate::core::fsx::set_mode(&mysqld, 0o755).unwrap();
    let before = std::fs::read_to_string(paths.mysql_cnf("8.4")).unwrap();

    for directive in ["!include /etc/other.cnf", "  !includedir /etc/my.cnf.d"] {
        let candidate = format!("{before}\n{directive}\n");
        let err = crate::mysql::editing::save_cnf(&paths, &mysqld, "8.4", &candidate).unwrap_err();
        assert_eq!(err.kind, crate::core::errors::ErrorKind::ConfigInvalid);
        assert_eq!(err.message, "StackPort my.cnf içinde !include desteklemez");
        assert_eq!(
            std::fs::read_to_string(paths.mysql_cnf("8.4")).unwrap(),
            before,
            "live file untouched"
        );
    }
    assert!(
        !tmp.path().join("ran.txt").exists(),
        "refused before mysqld --validate-config was ever run"
    );
}

// Review Important #3: readers take the last assignment; the managed writers must land in that
// same group, or the user's save is read back as the old value and looks lost.
#[test]
fn a_settings_save_writes_into_the_group_mysqld_honours() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    ensure_my_cnf(&paths, "8.4", Path::new("/b"), 3306).unwrap();
    let mysqld = tmp.path().join("mysqld");
    std::fs::write(&mysqld, "#!/bin/sh\nexit 0\n").unwrap();
    crate::core::fsx::set_mode(&mysqld, 0o755).unwrap();
    // The user appended a second [mysqld] group by hand; mysqld honours its values.
    let live = std::fs::read_to_string(paths.mysql_cnf("8.4")).unwrap();
    std::fs::write(
        paths.mysql_cnf("8.4"),
        format!("{live}\n[mysqld]\nport = 3399\nmax_connections = 300\n"),
    )
    .unwrap();

    let settings = MysqlSettings {
        max_connections: 200,
        ..MysqlSettings::default()
    };
    crate::mysql::editing::save_settings(&paths, &mysqld, "8.4", 13306, &settings).unwrap();

    let after = std::fs::read_to_string(paths.mysql_cnf("8.4")).unwrap();
    assert_eq!(
        read_settings(&after, Some("8.4")).max_connections,
        200,
        "the value the page reads back is the value that was saved: {after}"
    );
    assert_eq!(read_port_in(&after, Some("8.4")), Some(13306), "{after}");
    assert!(!after.contains("max_connections = 300"), "{after}");
    assert!(!after.contains("port = 3399"), "{after}");
}
