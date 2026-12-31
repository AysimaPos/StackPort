use super::*;
use std::ffi::{CString, OsString};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;

fn project_and_backups() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let project = tmp.path().join("shop");
    std::fs::create_dir_all(&project).unwrap();
    let backups = tmp.path().join("root/backups/env/shop");
    (tmp, project, backups)
}

fn mode_of(path: &Path) -> u32 {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

fn names_in(dir: &Path) -> Vec<OsString> {
    let mut names: Vec<OsString> = std::fs::read_dir(dir)
        .map(|entries| entries.flatten().map(|e| e.file_name()).collect())
        .unwrap_or_default();
    names.sort();
    names
}

#[test]
fn the_backup_lands_outside_the_project_and_stays_private() {
    let (_tmp, project, backups) = project_and_backups();
    let env = env_path(&project);
    std::fs::write(&env, "A=1\n").unwrap();
    std::fs::set_permissions(&env, std::fs::Permissions::from_mode(0o644)).unwrap();

    let backup = write_with_backup(&project, "A=2\n", &backups)
        .unwrap()
        .expect("a backup was taken");

    assert_eq!(read(&project).unwrap(), "A=2\n");
    assert_eq!(std::fs::read_to_string(&backup).unwrap(), "A=1\n");
    assert_eq!(backup.parent(), Some(backups.as_path()));
    assert!(backup
        .file_name()
        .unwrap()
        .to_string_lossy()
        .starts_with(".env.bak-"));
    assert_eq!(mode_of(&backup), 0o600, "a backup holds the same secrets");
    assert_eq!(
        mode_of(&backups),
        0o700,
        "and so does the folder it sits in"
    );
    assert_eq!(
        names_in(&project),
        vec![OsString::from(".env")],
        "nothing a git add . could sweep up is left in the project"
    );
}

#[test]
fn the_env_keeps_its_own_permission_bits() {
    for mode in [0o600, 0o644] {
        let (_tmp, project, backups) = project_and_backups();
        let env = env_path(&project);
        std::fs::write(&env, "A=1\n").unwrap();
        std::fs::set_permissions(&env, std::fs::Permissions::from_mode(mode)).unwrap();

        let backup = write_with_backup(&project, "A=2\n", &backups)
            .unwrap()
            .unwrap();

        assert_eq!(mode_of(&env), mode);
        assert_eq!(mode_of(&backup), 0o600);
    }
}

fn c(path: &Path) -> CString {
    CString::new(path.as_os_str().as_bytes()).unwrap()
}

fn set_xattr(path: &Path, value: &[u8]) {
    let name = CString::new("com.stackport.test").unwrap();
    let rc = unsafe {
        libc::setxattr(
            c(path).as_ptr(),
            name.as_ptr(),
            value.as_ptr().cast(),
            value.len(),
            0,
            0,
        )
    };
    assert_eq!(rc, 0, "could not set the test xattr");
}

fn has_xattr(path: &Path) -> bool {
    let name = CString::new("com.stackport.test").unwrap();
    let size = unsafe {
        libc::getxattr(
            c(path).as_ptr(),
            name.as_ptr(),
            std::ptr::null_mut(),
            0,
            0,
            0,
        )
    };
    size >= 0
}

#[test]
fn the_backup_carries_no_metadata_of_the_original() {
    let (_tmp, project, backups) = project_and_backups();
    let env = env_path(&project);
    std::fs::write(&env, "A=1\n").unwrap();
    std::fs::set_permissions(&env, std::fs::Permissions::from_mode(0o644)).unwrap();
    set_xattr(&env, b"secret-marker");
    assert!(has_xattr(&env), "the fixture itself carries the xattr");

    let backup = write_with_backup(&project, "A=2\n", &backups)
        .unwrap()
        .unwrap();

    assert_eq!(std::fs::read_to_string(&backup).unwrap(), "A=1\n");
    assert_eq!(mode_of(&backup), 0o600);
    assert!(
        !has_xattr(&backup),
        "the backup is written fresh, not cloned from a 0644 file"
    );
}

#[test]
fn only_the_newest_five_backups_are_kept() {
    let (_tmp, project, backups) = project_and_backups();
    std::fs::write(env_path(&project), "v0\n").unwrap();

    for version in 1..=7 {
        write_with_backup(&project, &format!("v{version}\n"), &backups)
            .unwrap()
            .expect("a backup per write");
    }

    let kept = names_in(&backups);
    assert_eq!(kept.len(), 5, "{kept:?}");
    let contents: Vec<String> = kept
        .iter()
        .map(|name| std::fs::read_to_string(backups.join(name)).unwrap())
        .collect();
    assert_eq!(
        contents,
        vec!["v2\n", "v3\n", "v4\n", "v5\n", "v6\n"],
        "the oldest go first and the names sort by time"
    );
}

#[test]
fn a_first_env_needs_no_backup() {
    let (_tmp, project, backups) = project_and_backups();

    assert_eq!(
        write_with_backup(&project, "A=1\n", &backups).unwrap(),
        None
    );

    assert_eq!(read(&project).unwrap(), "A=1\n");
    assert_eq!(mode_of(&env_path(&project)), 0o644);
    assert!(
        !backups.exists(),
        "no backup folder for a file that was not there"
    );
}

#[test]
fn a_symlinked_or_oversized_env_is_never_written_through() {
    let (_tmp, project, backups) = project_and_backups();
    let outside = project.join("secret");
    std::fs::write(&outside, "keep me\n").unwrap();
    std::os::unix::fs::symlink(&outside, env_path(&project)).unwrap();

    let err = write_with_backup(&project, "A=1\n", &backups).unwrap_err();
    assert_eq!(err.kind, crate::core::errors::ErrorKind::InvalidInput);
    assert_eq!(std::fs::read_to_string(&outside).unwrap(), "keep me\n");
    assert!(!backups.exists(), "a refusal leaves no backup behind");

    let (_tmp, project, backups) = project_and_backups();
    std::fs::write(env_path(&project), vec![b'x'; 1024 * 1024 + 1]).unwrap();
    let err = write_with_backup(&project, "A=1\n", &backups).unwrap_err();
    assert_eq!(err.kind, crate::core::errors::ErrorKind::InvalidInput);
    assert!(!backups.exists());
}

#[test]
fn copy_example_creates_env_once_and_reports_what_is_missing() {
    let (_tmp, project, _backups) = project_and_backups();
    let missing = copy_example(&project).unwrap_err();
    assert_eq!(missing.kind, crate::core::errors::ErrorKind::NotFound);

    let example = project.join(ENV_EXAMPLE);
    std::fs::write(&example, "APP_NAME=Laravel\n").unwrap();
    std::fs::set_permissions(&example, std::fs::Permissions::from_mode(0o600)).unwrap();
    copy_example(&project).unwrap();
    assert_eq!(read(&project).unwrap(), "APP_NAME=Laravel\n");
    assert_eq!(
        mode_of(&env_path(&project)),
        0o600,
        "the new .env takes the example's mode"
    );

    let again = copy_example(&project).unwrap_err();
    assert_eq!(again.kind, crate::core::errors::ErrorKind::Conflict);
}

#[test]
fn copy_example_refuses_an_env_in_any_shape_even_a_dangling_symlink() {
    let (_tmp, project, _backups) = project_and_backups();
    std::fs::write(project.join(ENV_EXAMPLE), "APP_NAME=Laravel\n").unwrap();
    let link = env_path(&project);
    std::os::unix::fs::symlink(project.join("nowhere"), &link).unwrap();

    let err = copy_example(&project).unwrap_err();

    assert_eq!(err.kind, crate::core::errors::ErrorKind::Conflict);
    let meta = std::fs::symlink_metadata(&link).unwrap();
    assert!(meta.file_type().is_symlink(), "the link is left as it was");
}

#[test]
fn read_reports_a_missing_env_and_refuses_an_oversized_or_non_utf8_one() {
    let (_tmp, project, _backups) = project_and_backups();
    assert_eq!(
        read(&project).unwrap_err().kind,
        crate::core::errors::ErrorKind::NotFound
    );

    std::fs::write(env_path(&project), vec![b'x'; 1024 * 1024 + 1]).unwrap();
    let big = read(&project).unwrap_err();
    assert_eq!(big.kind, crate::core::errors::ErrorKind::InvalidInput);
    assert!(!big.message.contains('x'), "no content in the message");

    std::fs::write(env_path(&project), [b'A', b'=', 0xff, b'\n']).unwrap();
    let broken = read(&project).unwrap_err();
    assert_eq!(broken.kind, crate::core::errors::ErrorKind::InvalidInput);
}

#[test]
fn a_second_backup_in_the_same_millisecond_gets_its_own_sortable_name() {
    let tmp = tempfile::tempdir().unwrap();
    // The stamp is pinned rather than taken from the clock: two `backup_name` calls almost
    // always land in the same millisecond, but "almost always" is not a test — straddling one
    // would quietly skip the counter branch this test exists for.
    let stamp = "20260917-120000.000";
    let first = backup_name_at(tmp.path(), stamp);
    assert_eq!(first, tmp.path().join(format!(".env.bak-{stamp}")));
    std::fs::write(&first, b"x").unwrap();

    let second = backup_name_at(tmp.path(), stamp);

    assert_eq!(
        second,
        tmp.path().join(format!(".env.bak-{stamp}-1")),
        "the counter branch has to be the one that answers"
    );
    assert!(
        second > first,
        "and it still sorts after it: {first:?} {second:?}"
    );

    std::fs::write(&second, b"x").unwrap();
    assert_eq!(
        backup_name_at(tmp.path(), stamp),
        tmp.path().join(format!(".env.bak-{stamp}-2")),
        "and the counter keeps climbing"
    );
}

#[test]
fn a_rotation_that_fails_does_not_undo_a_write_whose_backup_succeeded() {
    let (_tmp, project, backups) = project_and_backups();
    std::fs::write(env_path(&project), "APP_URL=http://old\n").unwrap();
    // Write + execute, no read: `make_backup`'s `DirBuilder` accepts the folder as it is, the
    // atomic write into it works, and only `rotate`'s `read_dir` fails with EACCES.
    std::fs::create_dir_all(&backups).unwrap();
    std::fs::set_permissions(&backups, std::fs::Permissions::from_mode(0o300)).unwrap();

    let made = write_with_backup(&project, "APP_URL=http://new\n", &backups);

    std::fs::set_permissions(&backups, std::fs::Permissions::from_mode(0o700)).unwrap();
    let backup = made
        .expect("housekeeping must not fail a write whose backup is already on disk")
        .expect("the existing .env was backed up");
    assert_eq!(
        std::fs::read_to_string(env_path(&project)).unwrap(),
        "APP_URL=http://new\n"
    );
    assert_eq!(
        std::fs::read_to_string(&backup).unwrap(),
        "APP_URL=http://old\n"
    );
}
