use super::*;

#[test]
fn a_crash_recovery_line_is_found_in_the_log_tail() {
    let log = "2026-09-17T10:00:00Z 0 [System] starting\n\
               2026-09-17T10:00:01Z 0 [Note] InnoDB: Database was not shut down normally!\n\
               2026-09-17T10:00:02Z 0 [Note] InnoDB: Starting crash recovery.\n\
               2026-09-17T10:00:09Z 0 [System] ready for connections\n";
    let marker = crash_marker(log).unwrap();
    assert!(marker.contains("Starting crash recovery"), "{marker}");
    assert_eq!(crash_marker("all fine here\n"), None);
    assert_eq!(crash_marker(""), None);
}

/// The doctor's half of the one staleness rule (fix round 1, I3): it asks
/// `core::fsx::stale_temps_in` — which is tested there against the sweep that removes by the
/// same rule — and only aggregates the directories `temp_dirs` named. Read-only, sorted, and a
/// directory that is not there contributes nothing.
#[test]
fn stale_temps_aggregates_every_named_directory_and_removes_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = crate::core::paths::Paths::new(tmp.path().join("root"));
    paths.ensure_layout().unwrap();
    let project = tmp.path().join("projects/shop");
    std::fs::create_dir_all(&project).unwrap();
    // A pid above macOS' default `kern.maxproc` ceiling: nothing can be running under it.
    let dead = 999_999u32;
    let in_project = project.join(format!("..env.tmp-{dead}"));
    let in_config = paths.config().join(format!(".sites.json.tmp-{dead}"));
    for path in [&in_project, &in_config] {
        std::fs::write(path, b"half written").unwrap();
        age(path, Duration::from_secs(2 * 3600));
    }
    let dirs = temp_dirs(&paths, &[project.clone(), tmp.path().join("gone")]);

    let found = stale_temps(&dirs);

    assert_eq!(found, vec![in_project.clone(), in_config.clone()]);
    assert!(
        in_project.exists() && in_config.exists(),
        "the doctor reports, it does not delete"
    );
    // The site folders are the caller's; without one, only StackPort's own config is looked at.
    assert_eq!(stale_temps(&temp_dirs(&paths, &[])), vec![in_config]);
}

#[test]
fn stale_temps_tolerates_a_directory_that_is_not_there() {
    assert!(stale_temps(&[std::path::PathBuf::from("/nonexistent-doctor-dir")]).is_empty());
}

/// Backdates `path`'s modification time by `by`.
fn age(path: &std::path::Path, by: Duration) {
    let when = std::time::SystemTime::now() - by;
    let file = std::fs::File::options().write(true).open(path).unwrap();
    file.set_modified(when).unwrap();
}
