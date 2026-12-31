use super::tests::{BY_IDENTIFIER, FOREIGN, OURS};
use super::*;
use std::os::unix::fs::PermissionsExt;

#[test]
fn remove_agents_deletes_only_ours_and_is_fine_with_no_directory() {
    let home = tempfile::tempdir().unwrap();
    assert!(
        remove_agents(home.path(), crate::core::paths::APP_IDENTIFIER, EXE_MARKER)
            .unwrap()
            .is_empty()
    );

    let dir = launch_agents_dir(home.path());
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("com.aysimapos.stackport.plist"), BY_IDENTIFIER).unwrap();
    std::fs::write(dir.join("com.example.updater.plist"), FOREIGN).unwrap();

    let removed =
        remove_agents(home.path(), crate::core::paths::APP_IDENTIFIER, EXE_MARKER).unwrap();

    assert_eq!(removed.len(), 1);
    assert!(!dir.join("com.aysimapos.stackport.plist").exists());
    assert!(
        dir.join("com.example.updater.plist").exists(),
        "never ours to delete"
    );
}

#[test]
fn remove_agents_leaves_foreign_files_on_disk() {
    let home = tempfile::tempdir().unwrap();
    let dir = launch_agents_dir(home.path());
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("StackPort.plist"), OURS).unwrap();
    std::fs::write(dir.join("com.example.updater.plist"), FOREIGN).unwrap();
    std::fs::write(dir.join("notes.txt"), OURS).unwrap();

    let removed =
        remove_agents(home.path(), crate::core::paths::APP_IDENTIFIER, EXE_MARKER).unwrap();

    assert_eq!(removed.len(), 1);
    assert!(!dir.join("StackPort.plist").exists());
    assert!(dir.join("com.example.updater.plist").exists());
    assert!(dir.join("notes.txt").exists());
}

#[test]
fn remove_agents_reports_the_file_it_could_not_delete() {
    let home = tempfile::tempdir().unwrap();
    let dir = launch_agents_dir(home.path());
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("StackPort.plist"), OURS).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o500)).unwrap();

    let result = remove_agents(home.path(), crate::core::paths::APP_IDENTIFIER, EXE_MARKER);

    // restore before any assertion can fail and skip the cleanup below
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();

    let err = result.unwrap_err();
    assert!(err.message.contains("StackPort.plist"), "{}", err.message);
}

/// Both agents are ours; one cannot be deleted. The loop used to return on the first error, so the
/// second file was never even attempted — and the caller was told nothing about what *had* been
/// removed. Every outcome is collected now.
#[test]
fn a_delete_error_on_the_first_agent_does_not_stop_the_second() {
    let home = tempfile::tempdir().unwrap();
    let dir = launch_agents_dir(home.path());
    std::fs::create_dir_all(&dir).unwrap();
    let locked = dir.join("StackPort.plist");
    let other = dir.join("com.aysimapos.stackport.plist");
    std::fs::write(&locked, OURS).unwrap();
    std::fs::write(&other, BY_IDENTIFIER).unwrap();
    // `chflags uchg` is the one way to make a single `remove_file` fail while its neighbour in the
    // same directory still succeeds (a read-only directory would block both). It is cleared again
    // below, before any assertion can fail and skip the cleanup.
    let locked_now = std::process::Command::new("/usr/bin/chflags")
        .arg("uchg")
        .arg(&locked)
        .status()
        .expect("chflags should be runnable");
    assert!(locked_now.success());

    let sweep = sweep_agents(home.path(), crate::core::paths::APP_IDENTIFIER, EXE_MARKER);

    let _ = std::process::Command::new("/usr/bin/chflags")
        .arg("nouchg")
        .arg(&locked)
        .status();
    assert_eq!(
        sweep.removed,
        vec![other.clone()],
        "the agent that could be removed was, whichever order they came in"
    );
    assert_eq!(sweep.failed.len(), 1, "{:?}", sweep.failed);
    assert_eq!(sweep.failed[0].0, locked);
    assert!(!other.exists());
    assert!(locked.exists());
}

/// Review Minor 6: `AppError::io` already put the OS reason in `details` ("Operation not
/// permitted" vs "Read-only file system"), and the summary used to overwrite it — so the uninstall
/// log said *that* a plist could not be deleted and never *why*.
#[test]
fn remove_agents_keeps_the_os_reason_in_details() {
    let home = tempfile::tempdir().unwrap();
    let dir = launch_agents_dir(home.path());
    std::fs::create_dir_all(&dir).unwrap();
    let locked = dir.join("StackPort.plist");
    let other = dir.join("com.aysimapos.stackport.plist");
    std::fs::write(&locked, OURS).unwrap();
    std::fs::write(&other, BY_IDENTIFIER).unwrap();
    assert!(std::process::Command::new("/usr/bin/chflags")
        .arg("uchg")
        .arg(&locked)
        .status()
        .expect("chflags should be runnable")
        .success());

    let err = remove_agents(home.path(), crate::core::paths::APP_IDENTIFIER, EXE_MARKER)
        .expect_err("one of the two could not be deleted");

    let _ = std::process::Command::new("/usr/bin/chflags")
        .arg("nouchg")
        .arg(&locked)
        .status();
    let details = err.details.clone().unwrap_or_default();
    assert!(
        details.to_lowercase().contains("not permitted"),
        "the OS reason survives: {details}"
    );
    assert!(
        details.contains(&other.display().to_string()),
        "and so does what the sweep did remove: {details}"
    );
}
