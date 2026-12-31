use super::block_tests::{tmp_home, ROOT};
use super::*;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

#[test]
fn a_symlinked_zshrc_is_edited_through_the_link_and_stays_a_symlink() {
    let home = tmp_home();
    let store = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let backups = root.path().join("backups/shell");
    let real = store.path().join("zshrc");
    std::fs::write(&real, "# dotfiles\n").unwrap();
    std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o600)).unwrap();
    std::os::unix::fs::symlink(&real, home.path().join(".zshrc")).unwrap();

    enable(home.path(), Path::new(ROOT), &backups).unwrap();

    assert!(
        std::fs::symlink_metadata(home.path().join(".zshrc"))
            .unwrap()
            .file_type()
            .is_symlink(),
        "the link itself must survive"
    );
    let text = std::fs::read_to_string(&real).unwrap();
    assert!(text.starts_with("# dotfiles\n"));
    assert_eq!(state_of(&text, Path::new(ROOT)), BlockState::Ok);
    assert_eq!(
        std::fs::metadata(&real).unwrap().permissions().mode() & 0o777,
        0o600,
        "the target's own mode is preserved"
    );

    disable(home.path(), Path::new(ROOT), &backups).unwrap();
    assert!(std::fs::symlink_metadata(home.path().join(".zshrc"))
        .unwrap()
        .file_type()
        .is_symlink());
    assert_eq!(std::fs::read_to_string(&real).unwrap(), "# dotfiles\n");
}

#[test]
fn a_broken_symlink_is_refused_rather_than_replaced_by_a_regular_file() {
    let home = tmp_home();
    let root = tempfile::tempdir().unwrap();
    let backups = root.path().join("backups/shell");
    std::os::unix::fs::symlink(root.path().join("nowhere"), home.path().join(".zshrc")).unwrap();

    let err = enable(home.path(), Path::new(ROOT), &backups).unwrap_err();

    assert_eq!(err.kind, crate::core::errors::ErrorKind::ConfigInvalid);
    assert!(std::fs::symlink_metadata(home.path().join(".zshrc"))
        .unwrap()
        .file_type()
        .is_symlink());
}

#[test]
fn a_broken_file_is_refused_by_name_and_left_byte_for_byte_alone() {
    let home = tmp_home();
    let root = tempfile::tempdir().unwrap();
    let backups = root.path().join("backups/shell");
    let broken = format!("# top\n{BEGIN}\nexport PATH=\"x\"\n");
    std::fs::write(home.path().join(".zshrc"), &broken).unwrap();

    let err = enable(home.path(), Path::new(ROOT), &backups).unwrap_err();
    assert_eq!(err.kind, crate::core::errors::ErrorKind::ConfigInvalid);
    assert!(err.message.contains(".zshrc"), "{}", err.message);
    assert!(err.hint.is_some());
    assert_eq!(
        std::fs::read_to_string(home.path().join(".zshrc")).unwrap(),
        broken
    );
    assert!(
        !backups.exists(),
        "a file we would not touch is not backed up either"
    );
    assert!(disable(home.path(), Path::new(ROOT), &backups).is_err());
}

/// Addendum A9 changed this rule: a broken `~/.bash_profile` no longer aborts the pass (it used
/// to, and zsh got nothing). It is skipped, byte for byte untouched, and zsh gets its block.
#[test]
fn a_broken_bash_profile_is_skipped_and_left_byte_for_byte_alone() {
    let home = tmp_home();
    let root = tempfile::tempdir().unwrap();
    let backups = root.path().join("backups/shell");
    std::fs::write(home.path().join(".zshrc"), "# z\n").unwrap();
    let broken = format!("# top\n{BEGIN}\nexport PATH=\"x\"\n");
    std::fs::write(home.path().join(".bash_profile"), &broken).unwrap();

    enable(home.path(), Path::new(ROOT), &backups).unwrap();

    let zshrc = std::fs::read_to_string(home.path().join(".zshrc")).unwrap();
    assert!(zshrc.starts_with("# z\n"), "{zshrc}");
    assert!(zshrc.contains(BEGIN), "zsh still gets its block: {zshrc}");
    assert_eq!(
        std::fs::read_to_string(home.path().join(".bash_profile")).unwrap(),
        broken,
        "a file StackPort will not edit is not edited"
    );
    assert!(
        !backups.join(".bash_profile").exists(),
        "and a file we would not touch is not backed up either"
    );
}

/// The `disable` half of the same A9 rule.
#[test]
fn disabling_skips_a_broken_bash_profile_and_still_cleans_zsh() {
    let home = tmp_home();
    let root = tempfile::tempdir().unwrap();
    let backups = root.path().join("backups/shell");
    // `.zshrc` already carries our block (state `Ok`), so `disable` has real work to do on it.
    let zshrc_before = format!("{}\n", block_body(Path::new(ROOT)));
    std::fs::write(home.path().join(".zshrc"), &zshrc_before).unwrap();
    let broken = format!("# top\n{BEGIN}\nexport PATH=\"x\"\n");
    std::fs::write(home.path().join(".bash_profile"), &broken).unwrap();

    disable(home.path(), Path::new(ROOT), &backups).unwrap();

    let zshrc = std::fs::read_to_string(home.path().join(".zshrc")).unwrap();
    assert!(
        !zshrc.contains(BEGIN),
        "the block is gone from zsh: {zshrc}"
    );
    assert_ne!(zshrc, zshrc_before);
    assert_eq!(
        std::fs::read_to_string(home.path().join(".bash_profile")).unwrap(),
        broken,
        "the broken bash file is skipped, not rewritten"
    );
}

#[test]
fn a_directory_in_place_of_the_startup_file_is_refused() {
    let home = tmp_home();
    let root = tempfile::tempdir().unwrap();
    let backups = root.path().join("backups/shell");
    std::fs::create_dir(home.path().join(".zshrc")).unwrap();

    let err = enable(home.path(), Path::new(ROOT), &backups).unwrap_err();

    assert_eq!(err.kind, crate::core::errors::ErrorKind::ConfigInvalid);
    assert!(home.path().join(".zshrc").is_dir(), "left alone");
}

// --- Plan 07, Task 3 --------------------------------------------------------------------------

/// A `~/.zshrc` that links to nothing resolves to no file at all, so `status` reported it as
/// `exists: false` / `Missing` — and the Settings page then offered to *add* the block, which
/// `write_target` refuses every single time (it will not replace a broken link with a regular
/// file). A state of its own is what lets the UI say what is actually wrong.
#[test]
fn a_broken_symlink_zshrc_reports_its_own_state_not_missing() {
    let home = tmp_home();
    let elsewhere = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(elsewhere.path().join("nowhere"), home.path().join(".zshrc"))
        .unwrap();

    let files = status(home.path(), Path::new(ROOT));

    assert_eq!(files.len(), 1);
    assert!(
        files[0].exists,
        "the startup file is there; it is its target that is not"
    );
    assert_eq!(files[0].state, BlockState::BrokenLink);
    assert_eq!(
        serde_json::to_value(&files[0].state).unwrap()["state"],
        "brokenLink"
    );
}

/// Review Minor 10: `~/.bash_profile` is managed only when it exists, and `is_file()` follows the
/// link — so a broken one was invisible: not listed, not reported, and silently skipped by an
/// `enable` that then claimed success. It is reported like `~/.zshrc` now, and `enable` refuses it
/// by name rather than replacing the link with a regular file.
#[test]
fn a_broken_symlink_bash_profile_is_reported_and_then_skipped() {
    let home = tmp_home();
    let elsewhere = tempfile::tempdir().unwrap();
    let backups = elsewhere.path().join("backups/shell");
    std::fs::write(home.path().join(".zshrc"), "# z\n").unwrap();
    std::os::unix::fs::symlink(
        elsewhere.path().join("nowhere"),
        home.path().join(".bash_profile"),
    )
    .unwrap();

    let files = status(home.path(), Path::new(ROOT));

    assert_eq!(files.len(), 2, "{files:?}");
    let bash = files
        .iter()
        .find(|f| f.path.ends_with(".bash_profile"))
        .expect("the broken link is listed");
    assert_eq!(bash.state, BlockState::BrokenLink);
    assert!(bash.exists);

    // A9: the broken link is *reported* (that is what `status` above is for, and what the
    // Settings page shows) but no longer aborts the pass — it is skipped and left as it was.
    enable(home.path(), Path::new(ROOT), &backups).unwrap();

    assert!(
        std::fs::symlink_metadata(home.path().join(".bash_profile"))
            .unwrap()
            .file_type()
            .is_symlink(),
        "the link is left exactly as it was"
    );
    assert!(!home.path().join(".bash_profile").exists());
}

/// Addendum A9: a dangling `~/.bash_profile` — a dotfiles repo whose target is not checked out,
/// the single most common way that file breaks — used to abort the whole pass, so **zsh** got no
/// PATH either. zsh is macOS's login shell and the reason the feature exists; bash is a courtesy
/// for a shell the user may not even run. So: warn and skip the bash file, write the zsh one.
#[test]
fn a_dangling_bash_profile_is_skipped_and_zsh_still_gets_its_path() {
    let home = tmp_home();
    let root = tempfile::tempdir().unwrap();
    let backups = root.path().join("backups/shell");
    std::fs::write(home.path().join(".zshrc"), "# z\n").unwrap();
    let dangling = home.path().join(".bash_profile");
    std::os::unix::fs::symlink(root.path().join("nowhere"), &dangling).unwrap();

    enable(home.path(), Path::new(ROOT), &backups).unwrap();

    let zshrc = std::fs::read_to_string(home.path().join(".zshrc")).unwrap();
    assert!(
        zshrc.contains(BEGIN),
        "zsh must still get its block: {zshrc}"
    );
    assert!(
        std::fs::symlink_metadata(&dangling)
            .unwrap()
            .file_type()
            .is_symlink(),
        "the user's own broken link is never replaced by a regular file"
    );
    assert!(!dangling.exists(), "and never given a target either");
}

/// The other half of A9: a broken block in `~/.zshrc` still aborts. The rule is about *which*
/// file, not about being lenient.
#[test]
fn a_broken_zshrc_still_aborts_even_when_bash_profile_is_fine() {
    let home = tmp_home();
    let root = tempfile::tempdir().unwrap();
    let backups = root.path().join("backups/shell");
    std::fs::write(
        home.path().join(".zshrc"),
        format!("# top\n{BEGIN}\nexport PATH=\"x\"\n"),
    )
    .unwrap();
    std::fs::write(home.path().join(".bash_profile"), "# b\n").unwrap();

    let err = enable(home.path(), Path::new(ROOT), &backups).unwrap_err();

    assert_eq!(err.kind, crate::core::errors::ErrorKind::ConfigInvalid);
    assert!(err.message.contains(".zshrc"), "{}", err.message);
    assert_eq!(
        std::fs::read_to_string(home.path().join(".bash_profile")).unwrap(),
        "# b\n",
        "an abort touches nothing at all"
    );
}
