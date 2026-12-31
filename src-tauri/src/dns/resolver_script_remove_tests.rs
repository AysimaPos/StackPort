use super::script_tests::{run_script, script_harness};
use super::*;

/// Review fix round 1 / IMPORTANT 3(a): `remove` must never delete a file StackPort didn't
/// write, even when asked to by name.
#[test]
fn the_script_remove_never_deletes_a_file_it_does_not_own() {
    let (_dir, script, target) = script_harness();
    std::fs::create_dir_all(&target).unwrap();
    std::fs::write(target.join("test"), "nameserver 10.0.0.1\n").unwrap();
    let out = run_script(&script, &target, &["remove", "35353", "test"]);
    assert!(out.status.success(), "{out:?}");
    assert!(target.join("test").exists(), "foreign file must survive");
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("skipped foreign test"),
        "{:?}",
        out.stdout
    );
}

/// A `remove` of a TLD that was never written is a no-op, not an error (unchanged
/// behaviour, kept as a regression guard while the `remove` branch is rewritten).
#[test]
fn the_script_remove_of_a_missing_file_is_a_no_op() {
    let (_dir, script, target) = script_harness();
    let out = run_script(&script, &target, &["remove", "35353", "nope"]);
    assert!(out.status.success(), "{out:?}");
}

/// Folded minor (a): `mkdir -p` must only happen for `add` — a `remove` against a resolver
/// dir that doesn't exist yet shouldn't conjure it into existence.
#[test]
fn the_script_does_not_create_the_resolver_dir_for_a_remove() {
    let (_dir, script, target) = script_harness();
    assert!(!target.exists());
    let out = run_script(&script, &target, &["remove", "35353", "test"]);
    assert!(out.status.success(), "{out:?}");
    assert!(!target.exists(), "remove must not create the resolver dir");
}

/// The file below differs from StackPort's own by exactly one extra newline — which is enough
/// to make it somebody else's file.
#[test]
fn the_script_remove_keeps_a_file_that_differs_only_by_a_trailing_newline() {
    let (_dir, script, target) = script_harness();
    std::fs::create_dir_all(&target).unwrap();
    let almost = format!("{}\n", expected_content(35353));
    std::fs::write(target.join("test"), &almost).unwrap();

    let out = run_script(&script, &target, &["remove", "35353", "test"]);

    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        std::fs::read_to_string(target.join("test")).unwrap(),
        almost,
        "a file that is not byte-for-byte ours must survive"
    );
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("skipped foreign test"),
        "{:?}",
        String::from_utf8_lossy(&out.stdout)
    );
}

/// …and the file that *is* byte-for-byte ours still goes, so the byte comparison did not just
/// make `remove` a no-op.
#[test]
fn the_script_remove_still_deletes_our_own_exact_file() {
    let (_dir, script, target) = script_harness();
    std::fs::create_dir_all(&target).unwrap();
    std::fs::write(target.join("test"), expected_content(35353)).unwrap();

    let out = run_script(&script, &target, &["remove", "35353", "test"]);

    assert!(out.status.success(), "{out:?}");
    assert!(!target.join("test").exists());
}
