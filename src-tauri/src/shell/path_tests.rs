use super::block_tests::{tmp_home, ROOT};
use super::*;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

#[test]
fn enable_writes_zshrc_backs_it_up_and_keeps_its_mode() {
    let home = tmp_home();
    let root = tempfile::tempdir().unwrap();
    let backups = root.path().join("backups/shell");
    let zshrc = home.path().join(".zshrc");
    std::fs::write(&zshrc, "# mine\n").unwrap();
    std::fs::set_permissions(&zshrc, std::fs::Permissions::from_mode(0o644)).unwrap();

    let status = enable(home.path(), Path::new(ROOT), &backups).unwrap();

    assert_eq!(status.len(), 1, "no .bash_profile on this home");
    assert_eq!(status[0].state, BlockState::Ok);
    assert!(status[0].exists);
    let text = std::fs::read_to_string(&zshrc).unwrap();
    assert!(text.starts_with("# mine\n"));
    assert_eq!(state_of(&text, Path::new(ROOT)), BlockState::Ok);
    assert_eq!(
        std::fs::metadata(&zshrc).unwrap().permissions().mode() & 0o777,
        0o644,
        "the user's own file mode is preserved"
    );
    assert_eq!(std::fs::read_dir(&backups).unwrap().count(), 1);
    let backup = std::fs::read_dir(&backups)
        .unwrap()
        .flatten()
        .next()
        .unwrap();
    assert_eq!(std::fs::read_to_string(backup.path()).unwrap(), "# mine\n");
}

#[test]
fn enabling_twice_writes_and_backs_up_only_once() {
    let home = tmp_home();
    let root = tempfile::tempdir().unwrap();
    let backups = root.path().join("backups/shell");
    std::fs::write(home.path().join(".zshrc"), "# mine\n").unwrap();

    enable(home.path(), Path::new(ROOT), &backups).unwrap();
    let mtime = std::fs::metadata(home.path().join(".zshrc"))
        .unwrap()
        .modified()
        .unwrap();
    enable(home.path(), Path::new(ROOT), &backups).unwrap();

    assert_eq!(
        std::fs::metadata(home.path().join(".zshrc"))
            .unwrap()
            .modified()
            .unwrap(),
        mtime,
        "an up-to-date block is not rewritten"
    );
    assert_eq!(std::fs::read_dir(&backups).unwrap().count(), 1);
}

#[test]
fn enable_creates_a_missing_zshrc_but_never_creates_bash_profile() {
    let home = tmp_home();
    let root = tempfile::tempdir().unwrap();
    let backups = root.path().join("backups/shell");

    let status = enable(home.path(), Path::new(ROOT), &backups).unwrap();

    assert_eq!(status.len(), 1);
    assert!(home.path().join(".zshrc").is_file());
    assert!(!home.path().join(".bash_profile").exists());
    assert_eq!(
        std::fs::metadata(home.path().join(".zshrc"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o644
    );
    // `fsx::backup_file` returns early for a file that does not exist and never creates the
    // directory, so "nothing was backed up" is the directory still being absent.
    assert!(!backups.exists(), "nothing existed to back up");
}

#[test]
fn disabling_on_a_home_without_a_zshrc_creates_nothing() {
    let home = tmp_home();
    let root = tempfile::tempdir().unwrap();
    let backups = root.path().join("backups/shell");

    let status = disable(home.path(), Path::new(ROOT), &backups).unwrap();

    assert_eq!(status.len(), 1);
    assert_eq!(status[0].state, BlockState::Missing);
    assert!(
        !home.path().join(".zshrc").exists(),
        "removing a block we never wrote must not leave an empty startup file behind"
    );
    assert!(!backups.exists());
}

#[test]
fn an_existing_bash_profile_is_edited_too_and_disable_cleans_both() {
    let home = tmp_home();
    let root = tempfile::tempdir().unwrap();
    let backups = root.path().join("backups/shell");
    std::fs::write(home.path().join(".zshrc"), "# z\n").unwrap();
    std::fs::write(home.path().join(".bash_profile"), "# b\n").unwrap();

    let status = enable(home.path(), Path::new(ROOT), &backups).unwrap();
    assert_eq!(status.len(), 2);
    assert!(status.iter().all(|f| f.state == BlockState::Ok));

    let status = disable(home.path(), Path::new(ROOT), &backups).unwrap();
    assert!(status.iter().all(|f| f.state == BlockState::Missing));
    assert_eq!(
        std::fs::read_to_string(home.path().join(".zshrc")).unwrap(),
        "# z\n"
    );
    assert_eq!(
        std::fs::read_to_string(home.path().join(".bash_profile")).unwrap(),
        "# b\n"
    );
}

#[test]
fn status_reports_every_file_without_writing_anything() {
    let home = tmp_home();
    std::fs::write(
        home.path().join(".zshrc"),
        format!("{}\n", block_body(Path::new("/Users/h/Other"))),
    )
    .unwrap();
    // Named `status_zshrc`/`status_empty` rather than the brief's `status` (deviation from the
    // brief): a `let status = status(..)` here shadows the `status` function for the rest of
    // this block, so a *second* `let status = status(..)` below would try to call the
    // `Vec<FileStatus>` binding as a function (rustc E0618). Same assertions throughout, just
    // non-shadowing names.
    let status_zshrc = status(home.path(), Path::new(ROOT));
    assert_eq!(status_zshrc.len(), 1);
    assert_eq!(
        status_zshrc[0].path,
        home.path().join(".zshrc").display().to_string()
    );
    assert!(status_zshrc[0].exists);
    assert_eq!(
        status_zshrc[0].state,
        BlockState::Stale {
            root: "/Users/h/Other".into()
        }
    );
    // a home without any startup file still reports .zshrc, as missing
    let empty = tmp_home();
    let status_empty = status(empty.path(), Path::new(ROOT));
    assert_eq!(status_empty.len(), 1);
    assert!(!status_empty[0].exists);
    assert_eq!(status_empty[0].state, BlockState::Missing);
}

#[test]
fn a_crlf_profile_keeps_its_line_endings() {
    let before = "# windows profile\r\nalias ll='ls -la'\r\n";
    let with = with_block(before, Path::new(ROOT)).unwrap();
    assert_eq!(
        with,
        format!("{before}\n{}\n", block_body(Path::new(ROOT))),
        "everything outside the block keeps its original bytes, including \\r\\n"
    );
    assert_eq!(without_block(&with).unwrap(), before);
}

#[test]
fn enable_then_disable_restores_the_file_byte_for_byte() {
    for before in ["# a\n", "# a\n\n\n"] {
        let home = tmp_home();
        let root_dir = tempfile::tempdir().unwrap();
        let backups = root_dir.path().join("backups/shell");
        std::fs::write(home.path().join(".zshrc"), before).unwrap();

        enable(home.path(), Path::new(ROOT), &backups).unwrap();
        disable(home.path(), Path::new(ROOT), &backups).unwrap();

        assert_eq!(
            std::fs::read_to_string(home.path().join(".zshrc")).unwrap(),
            before,
            "enable then disable must restore the file exactly for {before:?}"
        );
    }

    // A file that did not exist before `enable`: `disable` leaves an empty file rather than
    // deleting it or erroring — today's behaviour for "nothing outside the block", pinned here.
    let home = tmp_home();
    let root_dir = tempfile::tempdir().unwrap();
    let backups = root_dir.path().join("backups/shell");
    enable(home.path(), Path::new(ROOT), &backups).unwrap();
    disable(home.path(), Path::new(ROOT), &backups).unwrap();
    assert!(home.path().join(".zshrc").is_file());
    assert_eq!(
        std::fs::read_to_string(home.path().join(".zshrc")).unwrap(),
        ""
    );
}
