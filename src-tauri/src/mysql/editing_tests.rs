use super::*;
use crate::core::paths::Paths;
use crate::mysql::cnf::{ensure_my_cnf, read_settings, MysqlSettings};
use std::path::Path;

fn root() -> (tempfile::TempDir, Paths, std::path::PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    ensure_my_cnf(&paths, "8.4", Path::new("/b"), 3306).unwrap();
    let mysqld = tmp.path().join("mysqld");
    std::fs::write(&mysqld, "#!/bin/sh\ncnf=\"\"\nfor a in \"$@\"; do case \"$a\" in --defaults-file=*) cnf=\"${a#--defaults-file=}\";; esac; done\necho \"$cnf\" >> \"$(dirname \"$0\")/seen.txt\"\nif grep -q BROKEN \"$cnf\"; then echo 'mysqld: [ERROR] Wrong group definition' >&2; exit 1; fi\nexit 0\n").unwrap();
    crate::core::fsx::set_mode(&mysqld, 0o755).unwrap();
    (tmp, paths, mysqld)
}

#[test]
fn a_rejected_cnf_changes_nothing_and_leaves_no_scratch() {
    let (_tmp, paths, mysqld) = root();
    let before = read_cnf(&paths, "8.4").unwrap();
    let err = save_cnf(&paths, &mysqld, "8.4", "[mysqld\nBROKEN\n").unwrap_err();
    assert_eq!(err.kind, crate::core::errors::ErrorKind::ConfigInvalid);
    assert_eq!(read_cnf(&paths, "8.4").unwrap(), before);
    assert!(!paths.backups().join("mysql/8.4").exists());
    let scratch: Vec<_> = std::fs::read_dir(paths.mysql_tmp_dir().join("validate"))
        .map(|d| d.flatten().collect())
        .unwrap_or_default();
    assert!(scratch.is_empty());
}

#[test]
fn a_valid_cnf_is_backed_up_and_written_and_two_calls_use_distinct_scratch_paths() {
    let (tmp, paths, mysqld) = root();
    save_cnf(&paths, &mysqld, "8.4", "[mysqld]\nport = 3306\n").unwrap();
    save_cnf(
        &paths,
        &mysqld,
        "8.4",
        "[mysqld]\nport = 3306\nmax_connections = 60\n",
    )
    .unwrap();
    assert!(read_cnf(&paths, "8.4")
        .unwrap()
        .contains("max_connections = 60"));
    let backups: Vec<_> = std::fs::read_dir(paths.backups().join("mysql/8.4"))
        .unwrap()
        .flatten()
        .collect();
    assert_eq!(backups.len(), 2);
    let seen = std::fs::read_to_string(tmp.path().join("seen.txt")).unwrap();
    let paths_seen: Vec<&str> = seen.lines().collect();
    assert_eq!(paths_seen.len(), 2);
    assert_ne!(paths_seen[0], paths_seen[1]);
    assert!(paths_seen
        .iter()
        .all(|p| p.contains("/tmp/mysql/validate/") && p.ends_with("/my.cnf")));
}

// M3: `lower_case_table_names` cannot change after the data dictionary is initialized —
// `--validate-config` doesn't catch it (verified against 8.4.11), so `save_cnf` must.
#[test]
fn save_cnf_rejects_a_changed_lower_case_table_names_without_touching_the_live_file() {
    let (_tmp, paths, mysqld) = root();
    let before = read_cnf(&paths, "8.4").unwrap();
    assert!(before.contains("lower_case_table_names = 2"));
    let candidate = before.replace("lower_case_table_names = 2", "lower_case_table_names = 1");
    let err = save_cnf(&paths, &mysqld, "8.4", &candidate).unwrap_err();
    assert_eq!(err.kind, crate::core::errors::ErrorKind::ConfigInvalid);
    assert_eq!(
        read_cnf(&paths, "8.4").unwrap(),
        before,
        "live file must be byte-identical"
    );
    assert!(
        !paths.backups().join("mysql/8.4").exists(),
        "no backup dir entry"
    );
}

// New Breakage Minor 1 (final-touchup item 1): a live file already broken to a non-default
// value — a hand edit, or a raw-editor save made before the lock above existed — must stay
// repairable back to the default from the app. Without this, mysqld stays down (I1 would
// show MY-011087) with no way back short of editing my.cnf outside StackPort.
#[test]
fn save_cnf_accepts_repairing_a_broken_live_value_back_to_the_default() {
    let (_tmp, paths, mysqld) = root();
    let before = read_cnf(&paths, "8.4").unwrap();
    assert!(before.contains("lower_case_table_names = 2"));
    let broken = before.replace("lower_case_table_names = 2", "lower_case_table_names = 1");
    std::fs::write(paths.mysql_cnf("8.4"), &broken).unwrap();

    save_cnf(&paths, &mysqld, "8.4", &before).unwrap();

    assert!(read_cnf(&paths, "8.4")
        .unwrap()
        .contains("lower_case_table_names = 2"));
}

#[test]
fn save_cnf_accepts_another_key_change_while_a_broken_live_value_is_kept_as_is() {
    let (_tmp, paths, mysqld) = root();
    let before = read_cnf(&paths, "8.4").unwrap();
    let broken = before.replace("lower_case_table_names = 2", "lower_case_table_names = 1");
    std::fs::write(paths.mysql_cnf("8.4"), &broken).unwrap();
    assert!(broken.contains("max_connections = 50"));
    let candidate = broken.replace("max_connections = 50", "max_connections = 60");

    save_cnf(&paths, &mysqld, "8.4", &candidate).unwrap();

    let after = read_cnf(&paths, "8.4").unwrap();
    assert!(
        after.contains("lower_case_table_names = 1") && after.contains("max_connections = 60"),
        "{after}"
    );
}

#[test]
fn save_cnf_still_rejects_a_broken_live_value_changed_to_a_different_non_default_value() {
    let (_tmp, paths, mysqld) = root();
    let before = read_cnf(&paths, "8.4").unwrap();
    let broken = before.replace("lower_case_table_names = 2", "lower_case_table_names = 1");
    std::fs::write(paths.mysql_cnf("8.4"), &broken).unwrap();
    let candidate = broken.replace("lower_case_table_names = 1", "lower_case_table_names = 0");

    let err = save_cnf(&paths, &mysqld, "8.4", &candidate).unwrap_err();

    assert_eq!(err.kind, crate::core::errors::ErrorKind::ConfigInvalid);
    assert_eq!(
        read_cnf(&paths, "8.4").unwrap(),
        broken,
        "live file must be byte-identical"
    );
}

#[test]
fn save_cnf_accepts_a_candidate_whose_value_normalizes_equal_to_the_live_one() {
    let (_tmp, paths, mysqld) = root();
    let before = read_cnf(&paths, "8.4").unwrap();
    let candidate = before.replace(
        "lower_case_table_names = 2",
        "lower_case_table_names = 2 # keep",
    );
    save_cnf(&paths, &mysqld, "8.4", &candidate).unwrap();
}

#[test]
fn save_cnf_accepts_a_candidate_missing_the_line_when_the_live_default_matches() {
    let (_tmp, paths, mysqld) = root();
    let before = read_cnf(&paths, "8.4").unwrap();
    let candidate: String = before
        .lines()
        .filter(|l| !l.trim_start().starts_with("lower_case_table_names"))
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    save_cnf(&paths, &mysqld, "8.4", &candidate).unwrap();
}

#[test]
fn save_cnf_skips_the_lower_case_table_names_check_when_there_is_no_live_file_yet() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let mysqld = tmp.path().join("mysqld");
    std::fs::write(&mysqld, "#!/bin/sh\nexit 0\n").unwrap();
    crate::core::fsx::set_mode(&mysqld, 0o755).unwrap();
    save_cnf(
        &paths,
        &mysqld,
        "8.4",
        "[mysqld]\nlower_case_table_names = 1\n",
    )
    .unwrap();
}

#[test]
fn save_settings_validates_ranges_then_rewrites_only_managed_keys() {
    let (_tmp, paths, mysqld) = root();
    let bad = MysqlSettings {
        max_connections: 1,
        ..MysqlSettings::default()
    };
    assert_eq!(
        save_settings(&paths, &mysqld, "8.4", 3306, &bad)
            .unwrap_err()
            .kind,
        crate::core::errors::ErrorKind::InvalidInput
    );
    let current = read_cnf(&paths, "8.4").unwrap();
    // `render_my_cnf` (minijinja) does not end its output in a trailing newline, so one is
    // added explicitly here — otherwise "# keep me" would glue onto the [client] section's
    // `port` line and get overwritten as part of that key's rewrite below.
    std::fs::write(
        paths.mysql_cnf("8.4"),
        format!("{current}\n# keep me\nwait_timeout = 600\n"),
    )
    .unwrap();
    let s = MysqlSettings {
        max_connections: 120,
        performance_schema: true,
        ..MysqlSettings::default()
    };
    save_settings(&paths, &mysqld, "8.4", 3307, &s).unwrap();
    let after = read_cnf(&paths, "8.4").unwrap();
    assert!(after.contains("max_connections = 120") && after.contains("performance_schema = ON"));
    assert!(after.contains("# keep me") && after.contains("wait_timeout = 600"));
    assert_eq!(after.matches("port = 3307").count(), 2);
    assert_eq!(read_settings(&after, Some("8.4")), s);
}
