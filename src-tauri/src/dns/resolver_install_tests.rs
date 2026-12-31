use super::state_tests::root;
use super::*;
use crate::core::errors::ErrorKind;
use crate::process::cmd::fake::{fail, ok, FakeRunner};

#[test]
fn install_runs_one_admin_call_for_every_tld_that_needs_a_file() {
    let (_tmp, paths) = root();
    let fake = FakeRunner::new(vec![ok("")]);
    install(
        &fake,
        &paths,
        35353,
        &["test".into(), "localhost".into(), "localdev".into()],
    )
    .unwrap();
    let calls = fake.calls();
    assert_eq!(calls.len(), 1, "one password prompt for all TLDs");
    assert!(calls[0].args[2].ends_with("resolver.sh"));
    assert_eq!(&calls[0].args[3..], ["add", "35353", "test", "localdev"]);
}

#[test]
fn nothing_to_do_means_no_prompt_and_invalid_tlds_never_reach_osascript() {
    let (_tmp, paths) = root();
    let fake = FakeRunner::new(vec![]);
    install(&fake, &paths, 35353, &["localhost".into()]).unwrap();
    let err = install(&fake, &paths, 35353, &["ok".into(), "../etc".into()]).unwrap_err();
    assert_eq!(err.kind, ErrorKind::InvalidInput);
    assert!(fake.calls().is_empty());
}

#[test]
fn uninstall_passes_remove_and_a_cancel_surfaces_as_admin_cancelled() {
    let (_tmp, paths) = root();
    // uninstall_in so the "is this ours" check (fix round 1 / IMPORTANT 3) has a real,
    // on-disk file to find: the public `uninstall` always points at the real
    // `/etc/resolver`, which tests must never touch.
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("localdev"), expected_content(35353)).unwrap();
    let fake = FakeRunner::new(vec![
        ok(""),
        fail(1, "execution error: User canceled. (-128)"),
    ]);
    uninstall_in(&fake, &paths, dir.path(), 35353, &["localdev".into()]).unwrap();
    assert_eq!(&fake.calls()[0].args[3..], ["remove", "35353", "localdev"]);
    let err = uninstall_in(&fake, &paths, dir.path(), 35353, &["localdev".into()]).unwrap_err();
    assert_eq!(err.kind, ErrorKind::AdminCancelled);
}

/// Review fix round 1 / IMPORTANT 3(b): a foreign file (someone else's, or ours at a
/// different port) is never sent to the script, and asking to remove only foreign TLDs
/// means no admin prompt at all.
#[test]
fn uninstall_never_removes_a_tld_whose_file_is_not_ours() {
    let (_tmp, paths) = root();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("test"), "nameserver 10.0.0.1\n").unwrap();
    let fake = FakeRunner::new(vec![]);
    uninstall_in(&fake, &paths, dir.path(), 35353, &["test".into()]).unwrap();
    assert!(
        fake.calls().is_empty(),
        "no admin call for a foreign-only set"
    );
    assert!(dir.path().join("test").exists());
}

/// Review fix round 1 / IMPORTANT 3(b): a mixed batch only asks the script to remove the
/// TLDs that are provably StackPort's own.
#[test]
fn uninstall_removes_only_our_own_file() {
    let (_tmp, paths) = root();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("mine"), expected_content(35353)).unwrap();
    std::fs::write(dir.path().join("theirs"), "nameserver 10.0.0.1\n").unwrap();
    let fake = FakeRunner::new(vec![ok("")]);
    uninstall_in(
        &fake,
        &paths,
        dir.path(),
        35353,
        &["mine".into(), "theirs".into()],
    )
    .unwrap();
    let calls = fake.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(&calls[0].args[3..], ["remove", "35353", "mine"]);
}

/// M3: a file we wrote for an older `ports.dns` is still ours, so removing the TLD must
/// remove it — with *that* file's port, because the script's `remove` only deletes content
/// that matches the port it is given.
#[test]
fn uninstall_of_a_stale_file_passes_the_port_that_file_names() {
    let (_tmp, paths) = root();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("test"), expected_content(5300)).unwrap();
    let fake = FakeRunner::new(vec![ok("")]);

    uninstall_in(&fake, &paths, dir.path(), 35353, &["test".into()]).unwrap();

    let calls = fake.calls();
    assert_eq!(calls.len(), 1, "one prompt");
    assert_eq!(&calls[0].args[3..], ["remove", "5300", "test"]);
}

/// M3: the script can only be given one port per run, so a batch holding both a current and
/// an older file needs one call per distinct port — and nothing else is ever included.
#[test]
fn uninstall_groups_a_mixed_batch_by_the_port_each_file_names() {
    let (_tmp, paths) = root();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("now"), expected_content(35353)).unwrap();
    std::fs::write(dir.path().join("old"), expected_content(5300)).unwrap();
    std::fs::write(dir.path().join("older"), expected_content(5300)).unwrap();
    std::fs::write(dir.path().join("theirs"), "nameserver 10.0.0.1\n").unwrap();
    let fake = FakeRunner::new(vec![ok(""), ok("")]);

    uninstall_in(
        &fake,
        &paths,
        dir.path(),
        35353,
        &[
            "now".into(),
            "old".into(),
            "theirs".into(),
            "older".into(),
            "localhost".into(),
        ],
    )
    .unwrap();

    let calls = fake.calls();
    assert_eq!(calls.len(), 2, "one call per distinct port");
    assert_eq!(&calls[0].args[3..], ["remove", "35353", "now"]);
    assert_eq!(&calls[1].args[3..], ["remove", "5300", "old", "older"]);
}

/// M3: an install rewrites a stale file exactly like a missing one — same batch, same
/// single prompt, and the current port is what gets written.
#[test]
fn install_rewrites_a_stale_file_in_the_same_batch_as_a_missing_one() {
    let (_tmp, paths) = root();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("old"), expected_content(5300)).unwrap();
    assert_eq!(
        resolver_state(dir.path(), "old", 35353),
        ResolverState::Stale { port: 5300 }
    );
    let fake = FakeRunner::new(vec![ok("")]);

    install(&fake, &paths, 35353, &["old".into(), "new".into()]).unwrap();

    let calls = fake.calls();
    assert_eq!(calls.len(), 1, "one password prompt for the whole batch");
    assert_eq!(&calls[0].args[3..], ["add", "35353", "old", "new"]);
}
