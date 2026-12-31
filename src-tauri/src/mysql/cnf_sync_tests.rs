use super::*;
use crate::core::kvfile::{lookup, section_range};
use crate::core::paths::Paths;
use std::path::Path;

#[test]
fn sync_managed_paths_rewrites_path_keys_and_keeps_tuning_and_comments() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    ensure_my_cnf(&paths, "8.4", Path::new("/old/8.4.10"), 3306).unwrap();
    let stale = std::fs::read_to_string(paths.mysql_cnf("8.4")).unwrap();
    let with_comment = stale.replace("max_connections = 50", "# keep me\nmax_connections = 50");
    std::fs::write(paths.mysql_cnf("8.4"), &with_comment).unwrap();

    let changed = sync_managed_paths(&paths, "8.4", Path::new("/new/8.4.11")).unwrap();
    assert!(changed);
    let out = std::fs::read_to_string(paths.mysql_cnf("8.4")).unwrap();
    assert!(out.contains("basedir = /new/8.4.11"));
    assert!(!out.contains("basedir = /old/8.4.10"));
    assert!(out.contains("datadir = ") && out.contains("/data/mysql/8.4"));
    assert!(
        out.contains("# keep me") && out.contains("max_connections = 50"),
        "{out}"
    );

    // idempotent: syncing the same basedir again changes nothing
    assert!(!sync_managed_paths(&paths, "8.4", Path::new("/new/8.4.11")).unwrap());
    // no live file for that series: nothing to do, not an error
    assert!(!sync_managed_paths(&paths, "9.9", Path::new("/x")).unwrap());
}

// Item 10 (controller ruling A2-3): `sync_port` deliberately skips the backup rotation and the
// `mysqld --validate-config` round trip every other save makes. The value it writes is a `u16`
// the application itself produced, into a key it owns — there is nothing to validate and
// nothing worth rotating a backup for. This test pins the exception so nobody "fixes" it.
#[test]
fn sync_port_writes_without_a_backup_and_without_validating() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    ensure_my_cnf(&paths, "8.4", Path::new("/b"), 3306).unwrap();

    assert!(sync_port(&paths, "8.4", 13306).unwrap());

    let out = std::fs::read_to_string(paths.mysql_cnf("8.4")).unwrap();
    assert_eq!(out.matches("port = 13306").count(), 2, "{out}");
    assert!(
        !paths.backups().join("mysql").join("8.4").exists(),
        "no backup rotation: the app wrote a port it computed itself"
    );
    assert!(!sync_port(&paths, "8.4", 13306).unwrap(), "idempotent");
    assert!(
        !sync_port(&paths, "9.9", 13306).unwrap(),
        "no live file, nothing to do"
    );
}

// M2 (parked item 5 / review "probably already fixed"): a my.cnf whose `[client]` group is
// missing `socket`, or has no `[client]` group at all, still ends up with the managed
// `socket` key after a sync.
#[test]
fn sync_managed_paths_adds_the_client_socket_key_when_the_group_lacks_it() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    std::fs::create_dir_all(paths.mysql_config_dir("8.4")).unwrap();
    std::fs::write(
        paths.mysql_cnf("8.4"),
        "[mysqld]\nbasedir = /old\ndatadir = /old-data\n\n[client]\nport = 3306\n",
    )
    .unwrap();
    sync_managed_paths(&paths, "8.4", Path::new("/new")).unwrap();
    let out = std::fs::read_to_string(paths.mysql_cnf("8.4")).unwrap();
    let lines: Vec<String> = out.lines().map(str::to_string).collect();
    let range = section_range(&lines, "client").unwrap();
    let expected = paths.mysql_sock().display().to_string();
    assert_eq!(
        lookup(&lines, range, "socket").as_deref(),
        Some(expected.as_str())
    );
    // M4: `user` is not a StackPort-managed key — a sync must never introduce it.
    assert!(lookup(&lines, range, "user").is_none());
}

#[test]
fn sync_managed_paths_creates_the_client_section_when_it_is_entirely_absent() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    std::fs::create_dir_all(paths.mysql_config_dir("8.4")).unwrap();
    std::fs::write(paths.mysql_cnf("8.4"), "[mysqld]\nbasedir = /old\n").unwrap();
    sync_managed_paths(&paths, "8.4", Path::new("/new")).unwrap();
    let out = std::fs::read_to_string(paths.mysql_cnf("8.4")).unwrap();
    let lines: Vec<String> = out.lines().map(str::to_string).collect();
    let range = section_range(&lines, "client").expect("[client] section created");
    let expected = paths.mysql_sock().display().to_string();
    assert_eq!(
        lookup(&lines, range, "socket").as_deref(),
        Some(expected.as_str())
    );
    assert!(lookup(&lines, range, "user").is_none());
}

#[test]
fn sync_port_writes_into_the_last_group_and_reports_changed_only_when_it_changed() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    ensure_my_cnf(&paths, "8.4", Path::new("/b"), 3306).unwrap();
    let live = std::fs::read_to_string(paths.mysql_cnf("8.4")).unwrap();
    std::fs::write(
        paths.mysql_cnf("8.4"),
        format!("{live}\n[mysqld]\nport = 3399\n"),
    )
    .unwrap();

    assert!(sync_port(&paths, "8.4", 13306).unwrap(), "the port moved");
    let after = std::fs::read_to_string(paths.mysql_cnf("8.4")).unwrap();
    assert_eq!(
        read_port_in(&after, Some("8.4")),
        Some(13306),
        "the group mysqld honours carries the new port: {after}"
    );
    assert!(!after.contains("port = 3399"), "{after}");

    assert!(
        !sync_port(&paths, "8.4", 13306).unwrap(),
        "a boot that changes nothing must not report a change"
    );
}
