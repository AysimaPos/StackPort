use super::*;
use std::time::{Duration, Instant};

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

#[test]
fn captures_stdout_stderr_and_the_exit_code() {
    let out = SystemRunner
        .run(
            "/bin/sh",
            &args(&["-c", "echo out; echo err >&2; exit 3"]),
            None,
            Duration::from_secs(5),
        )
        .unwrap();
    assert_eq!(out.code, Some(3));
    assert!(!out.success());
    assert_eq!(out.stdout.trim(), "out");
    assert_eq!(out.stderr.trim(), "err");
}

#[test]
fn feeds_stdin_to_the_child() {
    let out = SystemRunner
        .run(
            "/bin/cat",
            &[],
            Some(b"hello stdin"),
            Duration::from_secs(5),
        )
        .unwrap();
    assert!(out.success());
    assert_eq!(out.stdout, "hello stdin");
}

#[test]
fn the_environment_is_scrubbed_down_to_path_home_and_user() {
    // `cargo test` runs this process with CARGO_* variables set; none may reach the child.
    assert!(
        std::env::vars().any(|(k, _)| k.starts_with("CARGO_")),
        "fixture sanity"
    );
    let out = SystemRunner
        .run("/usr/bin/env", &[], None, Duration::from_secs(5))
        .unwrap();
    assert!(!out.stdout.contains("CARGO_"), "{}", out.stdout);
    assert!(
        out.stdout.contains(&format!("PATH={SYSTEM_PATH}")),
        "{}",
        out.stdout
    );
}

#[test]
fn a_tool_that_outlives_the_timeout_is_killed_and_reported() {
    let started = Instant::now();
    let err = SystemRunner
        .run(
            "/bin/sleep",
            &args(&["5"]),
            None,
            Duration::from_millis(200),
        )
        .unwrap_err();
    assert_eq!(err.kind, crate::core::errors::ErrorKind::Timeout);
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "{:?}",
        started.elapsed()
    );
}

#[test]
fn a_child_that_never_reads_a_large_stdin_still_times_out() {
    let payload = vec![b'x'; 1024 * 1024];
    let started = Instant::now();
    let err = SystemRunner
        .run(
            "/bin/sleep",
            &args(&["5"]),
            Some(&payload),
            Duration::from_millis(300),
        )
        .unwrap_err();
    assert_eq!(err.kind, crate::core::errors::ErrorKind::Timeout);
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "{:?}",
        started.elapsed()
    );
}

#[test]
fn a_missing_program_is_an_error_not_a_panic() {
    let err = SystemRunner
        .run("/nonexistent/tool", &[], None, Duration::from_secs(1))
        .unwrap_err();
    assert_eq!(err.kind, crate::core::errors::ErrorKind::NotFound);
}

#[test]
fn the_fake_replays_outputs_in_order_and_records_calls() {
    use super::fake::{fail, ok, FakeRunner};
    let fake = FakeRunner::new(vec![ok("first"), fail(1, "second failed")]);
    let a = fake
        .run(
            "/usr/bin/tool",
            &args(&["a"]),
            Some(b"in"),
            Duration::from_secs(1),
        )
        .unwrap();
    let b = fake
        .run("/usr/bin/tool", &args(&["b"]), None, Duration::from_secs(1))
        .unwrap();
    assert_eq!(a.stdout, "first");
    assert_eq!((b.code, b.stderr.as_str()), (Some(1), "second failed"));
    let calls = fake.calls();
    assert_eq!(calls[0].args, args(&["a"]));
    assert_eq!(calls[0].stdin.as_deref(), Some(&b"in"[..]));
    assert_eq!(calls[1].stdin, None);
    // Running out of scripted outputs is loud, so a test notices an unexpected command.
    assert!(fake
        .run("/usr/bin/tool", &[], None, Duration::from_secs(1))
        .is_err());
}
