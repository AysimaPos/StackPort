use super::*;

#[test]
fn write_atomic_creates_parents_and_leaves_no_temp() {
    let tmp = tempfile::tempdir().unwrap();
    let target = tmp.path().join("a/b/c.txt");
    write_atomic_str(&target, "hello").unwrap();
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "hello");
    let leftovers: Vec<_> = std::fs::read_dir(target.parent().unwrap())
        .unwrap()
        .flatten()
        .collect();
    assert_eq!(leftovers.len(), 1);
}

#[test]
fn write_atomic_leaves_a_private_file_and_honours_an_explicit_mode() {
    let tmp = tempfile::tempdir().unwrap();
    let private = tmp.path().join("stackport.json");
    write_atomic_str(&private, "{}").unwrap();
    assert_eq!(mode_of(&private), 0o600);
    let shared = tmp.path().join("php.ini");
    write_atomic_with_mode(&shared, b"x", 0o644).unwrap();
    assert_eq!(mode_of(&shared), 0o644);
    // a temp file left behind by an earlier (crashed) run must not block the next write
    let stale = tmp
        .path()
        .join(format!(".php.ini.tmp-{}", std::process::id()));
    std::fs::write(&stale, b"stale").unwrap();
    write_atomic_with_mode(&shared, b"y", 0o644).unwrap();
    assert_eq!(std::fs::read(&shared).unwrap(), b"y");
    assert!(!stale.exists());
}

fn mode_of(path: &Path) -> u32 {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[test]
fn backup_rotates_to_keep_newest() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("php.ini");
    let backups = tmp.path().join("backups");
    for i in 0..4 {
        write_atomic_str(&file, &format!("v{i}")).unwrap();
        backup_file(&file, &backups, 2).unwrap().unwrap();
    }
    let mut names: Vec<String> = std::fs::read_dir(&backups)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names.len(), 2);
    let newest = std::fs::read_to_string(backups.join(names.last().unwrap())).unwrap();
    assert_eq!(newest, "v3");
}

#[test]
fn backup_of_missing_file_is_none() {
    let tmp = tempfile::tempdir().unwrap();
    assert!(
        backup_file(&tmp.path().join("nope"), &tmp.path().join("b"), 3)
            .unwrap()
            .is_none()
    );
}

/// A directory the user has made read-only (or a volume that went read-only under the app)
/// is the one failure path that used to leave a `.<name>.tmp-<pid>` behind *and* name the
/// temp file rather than the file the user was saving.
#[test]
fn a_write_into_a_read_only_directory_reports_the_path_and_leaves_no_temp_file() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("locked");
    std::fs::create_dir_all(&dir).unwrap();
    let target = dir.join("php.ini");
    set_mode(&dir, 0o500).unwrap();

    let err = write_atomic_str(&target, "memory_limit = 1G").unwrap_err();

    assert!(
        err.message.contains(&target.display().to_string()),
        "the message names the file the user was saving, not the temp: {err:?}"
    );
    set_mode(&dir, 0o700).unwrap();
    let leftovers: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        leftovers.iter().all(|n| !n.starts_with('.')),
        "a failed write leaves no temp file: {leftovers:?}"
    );
}

/// Sets a file's mtime `age` into the past, so the sweep's "older than" arm is exercised
/// without the test sleeping for an hour.
fn age(path: &Path, age: std::time::Duration) {
    let when = std::time::SystemTime::now() - age;
    let file = fs::OpenOptions::new().write(true).open(path).unwrap();
    file.set_times(fs::FileTimes::new().set_modified(when).set_accessed(when))
        .unwrap();
}

#[test]
fn the_stale_temp_sweep_removes_an_old_orphan_and_leaves_a_fresh_one() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    // A pid above macOS' default `kern.maxproc` ceiling: nothing can be running under it.
    let dead = 999_999u32;
    let old_orphan = dir.join(format!(".env.tmp-{dead}"));
    std::fs::write(&old_orphan, "half written").unwrap();
    age(&old_orphan, std::time::Duration::from_secs(2 * 3600));
    let fresh_orphan = dir.join(format!(".php.ini.tmp-{dead}"));
    std::fs::write(&fresh_orphan, "in flight").unwrap();
    // Our own pid: a write that is happening right now, whatever its mtime says.
    let ours = dir.join(format!(".my.cnf.tmp-{}", std::process::id()));
    std::fs::write(&ours, "ours").unwrap();
    age(&ours, std::time::Duration::from_secs(2 * 3600));
    let real_file = dir.join(".env");
    std::fs::write(&real_file, "APP_ENV=local").unwrap();
    age(&real_file, std::time::Duration::from_secs(2 * 3600));

    let removed = sweep_stale_temps(dir, std::time::Duration::from_secs(3600));

    assert_eq!(removed, 1);
    assert!(!old_orphan.exists());
    assert!(
        fresh_orphan.exists(),
        "a temp younger than the cutoff stays"
    );
    assert!(ours.exists(), "a live pid's temp is never swept");
    assert!(
        real_file.exists(),
        "a dotfile that is not a temp is never touched"
    );
    assert_eq!(
        sweep_stale_temps(
            &dir.join("does-not-exist"),
            std::time::Duration::from_secs(3600)
        ),
        0
    );
}

#[test]
fn read_string_reports_not_found() {
    let tmp = tempfile::tempdir().unwrap();
    let err = read_string(&tmp.path().join("missing")).unwrap_err();
    assert_eq!(err.kind, crate::core::errors::ErrorKind::NotFound);
}

/// One staleness rule, two callers (fix round 1, I3): the System Doctor lists what it would
/// remove and removes nothing; the fix removes it. Both ask this function, so a change to the
/// name shape, the liveness test or the cutoff can never make the doctor show files the fix
/// leaves behind — or remove files the doctor never showed.
#[test]
fn stale_temps_in_lists_exactly_what_the_sweep_then_removes() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let dead = 999_999u32;
    let orphan = dir.join(format!(".env.tmp-{dead}"));
    std::fs::write(&orphan, "half written").unwrap();
    age(&orphan, std::time::Duration::from_secs(2 * 3600));
    let fresh = dir.join(format!(".php.ini.tmp-{dead}"));
    std::fs::write(&fresh, "in flight").unwrap();
    let ours = dir.join(format!(".my.cnf.tmp-{}", std::process::id()));
    std::fs::write(&ours, "ours").unwrap();
    age(&ours, std::time::Duration::from_secs(2 * 3600));
    let hour = std::time::Duration::from_secs(3600);

    let listed = stale_temps_in(dir, hour);

    assert_eq!(listed, vec![orphan.clone()]);
    assert!(orphan.exists(), "listing removes nothing");

    let removed = sweep_stale_temps(dir, hour);

    assert_eq!(removed, listed.len());
    assert!(!orphan.exists());
    assert!(fresh.exists() && ours.exists());
    assert!(stale_temps_in(dir, hour).is_empty());
    assert!(stale_temps_in(&dir.join("does-not-exist"), hour).is_empty());
}
