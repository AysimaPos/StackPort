//! "The running process predates this configuration file."
//!
//! mysqld reads `my.cnf` once, at startup: a saved change only takes effect after a restart.
//! Comparing the file's mtime with the supervisor's `started_at` makes that flag survive a page
//! reload (and an app restart), which a banner living in the React page never could.
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// The newest modification time among the files that exist; `None` when none does.
pub fn newest_mtime(files: &[PathBuf]) -> Option<SystemTime> {
    files
        .iter()
        .filter_map(|f| std::fs::metadata(f).ok()?.modified().ok())
        .max()
}

/// True when `file` exists, `started_at` parses as RFC 3339 and the file was modified after it.
/// Every unknown — no process running, no file, an unreadable clock — answers `false`: a flag
/// that cries wolf is worse than one that stays quiet, and the user can always restart by hand.
pub fn config_newer_than_start(file: &Path, started_at: Option<&str>) -> bool {
    let Some(started_at) = started_at else {
        return false;
    };
    let Ok(started) = chrono::DateTime::parse_from_rfc3339(started_at) else {
        return false;
    };
    // Read straight off `file` rather than through `newest_mtime`, which takes a slice and so
    // cost a `PathBuf` allocation per call for a list of exactly one.
    let Ok(modified) = std::fs::metadata(file).and_then(|m| m.modified()) else {
        return false;
    };
    let started: SystemTime = started.with_timezone(&chrono::Utc).into();
    // Strictly newer. A save that lands on the same instant the process started is the process
    // reading the file it was just given, not a change it has missed.
    modified > started
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime};

    fn rfc3339(at: SystemTime) -> String {
        chrono::DateTime::<chrono::Local>::from(at).to_rfc3339()
    }

    #[test]
    fn a_file_written_after_the_process_started_asks_for_a_restart() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("my.cnf");
        std::fs::write(&file, "[mysqld]\nport = 3306\n").unwrap();
        let started = rfc3339(SystemTime::now() - Duration::from_secs(60));
        assert!(config_newer_than_start(&file, Some(&started)));
    }

    #[test]
    fn a_file_older_than_the_process_does_not() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("my.cnf");
        std::fs::write(&file, "x").unwrap();
        let started = rfc3339(SystemTime::now() + Duration::from_secs(60));
        assert!(!config_newer_than_start(&file, Some(&started)));
    }

    #[test]
    fn nothing_running_and_nothing_readable_never_asks_for_a_restart() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("my.cnf");
        std::fs::write(&file, "x").unwrap();
        // not running
        assert!(!config_newer_than_start(&file, None));
        // no such file
        assert!(!config_newer_than_start(
            &tmp.path().join("missing.cnf"),
            Some(&rfc3339(SystemTime::now() - Duration::from_secs(60)))
        ));
        // an unparseable timestamp is treated as "unknown", never as "restart needed"
        assert!(!config_newer_than_start(&file, Some("not a timestamp")));
    }

    /// The boundary this flag turns on, pinned: `modified == started` is **not** newer. Nothing
    /// else in the tree pins it, and a `>=` here would put a "restart needed" banner on every
    /// mysqld that was started by the very save that wrote its `my.cnf`.
    #[test]
    fn a_file_whose_mtime_is_exactly_the_start_time_does_not_ask_for_a_restart() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("my.cnf");
        std::fs::write(&file, "[mysqld]\n").unwrap();
        let modified = std::fs::metadata(&file).unwrap().modified().unwrap();
        assert!(!config_newer_than_start(&file, Some(&rfc3339(modified))));
        // One nanosecond later on the clock and it is a change the process has missed.
        let a_hair_earlier = rfc3339(modified - Duration::from_nanos(1));
        assert!(config_newer_than_start(&file, Some(&a_hair_earlier)));
    }

    #[test]
    fn newest_mtime_picks_the_latest_of_the_files_that_exist() {
        let tmp = tempfile::tempdir().unwrap();
        let old = tmp.path().join("a");
        let new = tmp.path().join("b");
        std::fs::write(&old, "a").unwrap();
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(&new, "b").unwrap();
        let newest = newest_mtime(&[old.clone(), tmp.path().join("missing"), new.clone()]).unwrap();
        assert_eq!(newest, std::fs::metadata(&new).unwrap().modified().unwrap());
        assert!(newest_mtime(&[tmp.path().join("missing")]).is_none());
        assert!(newest_mtime(&[]).is_none());
    }
}
