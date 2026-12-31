use super::*;

/// The real script, unprivileged, against a scratch directory.
#[test]
fn the_script_writes_and_removes_resolver_files_and_refuses_bad_input() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("resolver.sh");
    std::fs::write(&script, RESOLVER_SCRIPT).unwrap();
    let target = dir.path().join("resolver");
    let run = |args: &[&str]| {
        std::process::Command::new("/bin/sh")
            .arg(&script)
            .args(args)
            .env("STACKPORT_RESOLVER_DIR", &target)
            .output()
            .unwrap()
    };
    assert!(run(&["add", "35353", "test", "localdev"]).status.success());
    assert_eq!(
        std::fs::read_to_string(target.join("test")).unwrap(),
        expected_content(35353)
    );
    assert_eq!(
        std::fs::metadata(target.join("localdev"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o644
    );
    assert!(run(&["remove", "35353", "localdev"]).status.success());
    assert!(!target.join("localdev").exists() && target.join("test").exists());
    assert_eq!(run(&["add", "35353", "../evil"]).status.code(), Some(65));
    assert_eq!(run(&["add", "35353", "local"]).status.code(), Some(65));
    assert_eq!(run(&["add", "53x", "test"]).status.code(), Some(65));
    assert_eq!(
        run(&["frobnicate", "35353", "test"]).status.code(),
        Some(64)
    );
    assert_eq!(run(&["add", "35353"]).status.code(), Some(64));
    assert!(!dir.path().join("evil").exists());
}

/// Shared by the fix-round script tests below: writes `RESOLVER_SCRIPT` to a temp dir and
/// returns a closure that runs it unprivileged against a fresh `resolver` subdirectory.
pub(super) fn script_harness() -> (tempfile::TempDir, std::path::PathBuf, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("resolver.sh");
    std::fs::write(&script, RESOLVER_SCRIPT).unwrap();
    let target = dir.path().join("resolver");
    (dir, script, target)
}

pub(super) fn run_script(
    script: &std::path::Path,
    target: &std::path::Path,
    args: &[&str],
) -> std::process::Output {
    run_script_env(script, target, args, &[])
}

/// `run_script` plus extra environment variables, for the locale test.
pub(super) fn run_script_env(
    script: &std::path::Path,
    target: &std::path::Path,
    args: &[&str],
    env: &[(&str, &str)],
) -> std::process::Output {
    let mut cmd = std::process::Command::new("/bin/sh");
    cmd.arg(script)
        .args(args)
        .env("STACKPORT_RESOLVER_DIR", target);
    for (k, v) in env {
        cmd.env(k, v);
    }
    cmd.output().unwrap()
}

/// Review fix round 1 / IMPORTANT 1: `grep -qE` is line-oriented, so a TLD containing a
/// newline whose first line happens to be a valid label slipped through.
#[test]
fn the_script_rejects_a_tld_with_an_embedded_newline_and_creates_nothing() {
    let (_dir, script, target) = script_harness();
    let out = run_script(&script, &target, &["add", "35353", "ok\nrm -rf /"]);
    assert_eq!(out.status.code(), Some(65), "{out:?}");
    assert!(!target.exists(), "nothing should have been written");
}

/// Review fix round 1 / IMPORTANT 1: `localhost` must be refused by the script itself, not
/// just filtered out on the Rust side — macOS resolves `*.localhost` without a file.
#[test]
fn the_script_rejects_localhost_as_a_tld() {
    let (_dir, script, target) = script_harness();
    let out = run_script(&script, &target, &["add", "35353", "localhost"]);
    assert_eq!(out.status.code(), Some(65));
    assert!(!target.exists());
}

/// Review fix round 1 / IMPORTANT 2 and final review / item 7: can't run the script as root
/// in a test, so this pins the source text instead — `PATH` is fixed *before* anything
/// resolves a bare tool name, so the `id -u` the root pin rests on can never be a caller's
/// own `id`, and the directory the pin falls back to is the real one.
#[test]
fn the_script_pins_its_path_before_it_looks_at_the_environment() {
    let path_pin = RESOLVER_SCRIPT
        .find("PATH=/usr/bin:/bin:/usr/sbin:/sbin")
        .expect("missing the PATH pin");
    let first_id = RESOLVER_SCRIPT
        .find("id -u")
        .expect("missing the root check");
    assert!(
        path_pin < first_id,
        "PATH must be pinned before the first bare tool name is resolved"
    );
    assert!(
        RESOLVER_SCRIPT.contains("export LC_ALL=C"),
        "missing the locale pin"
    );
    assert!(
        RESOLVER_SCRIPT.contains("trap "),
        "missing the temp-file cleanup trap"
    );
}

/// Final review / item 7: bash 3.2 compares `[a-z]` by the locale's collation, so under
/// `en_US.UTF-8` an upper-case TLD slipped past `*[!a-z0-9-]*`. The script pins `LC_ALL=C`,
/// so the ranges are byte ranges whatever the caller's environment says.
#[test]
fn the_script_refuses_an_uppercase_tld_even_under_a_utf8_locale() {
    let (_dir, script, target) = script_harness();
    let out = run_script_env(
        &script,
        &target,
        &["add", "35353", "TEST"],
        &[("LC_ALL", "en_US.UTF-8"), ("LANG", "en_US.UTF-8")],
    );
    assert_eq!(out.status.code(), Some(65), "{out:?}");
    assert!(!target.exists(), "nothing should have been written");
}

/// Final review / item 7: the numeric `-lt`/`-gt` test is only reached for a plain decimal
/// number — a huge value would overflow the shell's arithmetic and a leading zero would be
/// read as octal, and neither can ever match the content the `remove` branch compares.
#[test]
fn the_script_rejects_a_port_that_is_not_a_plain_one_to_five_digit_number() {
    let (_dir, script, target) = script_harness();
    for bad in ["99999999999999999999", "00035353", "0", "65536", ""] {
        assert_eq!(
            run_script(&script, &target, &["add", bad, "test"])
                .status
                .code(),
            Some(65),
            "port {bad:?} should have been refused"
        );
    }
    assert!(!target.exists(), "nothing should have been written");
    for good in ["1", "65535"] {
        let out = run_script(&script, &target, &["add", good, "test"]);
        assert!(out.status.success(), "port {good:?}: {out:?}");
        assert_eq!(
            std::fs::read_to_string(target.join("test")).unwrap(),
            format!("nameserver 127.0.0.1\nport {good}\n")
        );
    }
}

/// Final review / item 7: the batch is all-or-nothing. A directory where a resolver file
/// belongs has to be found before anything is written *or* removed, otherwise the first
/// TLDs of the batch are already applied when a later one fails.
#[test]
fn the_script_checks_every_target_before_it_touches_any_of_them() {
    let (_dir, script, target) = script_harness();
    std::fs::create_dir_all(&target).unwrap();
    std::fs::write(target.join("one"), expected_content(35353)).unwrap();
    std::fs::create_dir_all(target.join("two")).unwrap();
    std::fs::write(target.join("three"), expected_content(35353)).unwrap();

    let out = run_script(
        &script,
        &target,
        &["remove", "35353", "one", "two", "three"],
    );

    assert_eq!(out.status.code(), Some(65), "{out:?}");
    assert!(
        target.join("one").exists(),
        "the first TLD must not have been removed before the batch was checked"
    );
    assert!(target.join("three").exists());
}

/// Final review / item 7: a failed `chmod`/`mv` must not leave `<tld>.stackport.<pid>`
/// behind in `/etc/resolver`. An immutable destination file is the one way to make `mv`
/// fail unprivileged, and it leaves the temp file exactly where the trap has to find it.
#[test]
fn the_script_removes_its_temp_file_when_the_write_fails() {
    let (_dir, script, target) = script_harness();
    std::fs::create_dir_all(&target).unwrap();
    let blocked = target.join("test");
    std::fs::write(&blocked, "locked\n").unwrap();
    assert!(std::process::Command::new("/usr/bin/chflags")
        .arg("uchg")
        .arg(&blocked)
        .status()
        .unwrap()
        .success());

    let out = run_script(&script, &target, &["add", "35353", "test"]);

    let leftovers: Vec<String> = std::fs::read_dir(&target)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.contains(".stackport."))
        .collect();
    // Undo the flag before the assertions so a failure still lets the temp dir go away.
    let _ = std::process::Command::new("/usr/bin/chflags")
        .arg("nouchg")
        .arg(&blocked)
        .status();
    assert!(!out.status.success(), "the write really has to fail here");
    assert!(leftovers.is_empty(), "stray temp file(s): {leftovers:?}");
}

/// Folded minor (a): writing over an existing directory must fail loudly — `mv` moving the
/// temp file *into* the directory and reporting success is exactly the wrong outcome.
#[test]
fn the_script_refuses_to_write_over_an_existing_directory() {
    let (_dir, script, target) = script_harness();
    std::fs::create_dir_all(target.join("test")).unwrap();
    let out = run_script(&script, &target, &["add", "35353", "test"]);
    assert_eq!(out.status.code(), Some(65), "{out:?}");
}

/// Folded minor (a): port must be a real port number, not just digits.
#[test]
fn the_script_rejects_a_port_outside_1_65535() {
    let (_dir, script, target) = script_harness();
    assert_eq!(
        run_script(&script, &target, &["add", "0", "test"])
            .status
            .code(),
        Some(65)
    );
    assert_eq!(
        run_script(&script, &target, &["add", "70000", "test"])
            .status
            .code(),
        Some(65)
    );
    assert!(!target.exists());
}

/// Final review / Plan 07: `expected=$(printf …)` and `actual=$(cat …)` both lose every
/// trailing newline to command substitution, so a file that is *not* byte-for-byte ours
/// compared equal and was deleted. The comparison reads the file itself now.
#[test]
fn the_script_compares_bytes_instead_of_command_substitutions() {
    assert!(
        RESOLVER_SCRIPT.contains("cmp -s -"),
        "the remove branch must compare bytes with cmp"
    );
    assert!(
        !RESOLVER_SCRIPT.contains("$(cat "),
        "a $(cat …) comparison strips trailing newlines"
    );
}
