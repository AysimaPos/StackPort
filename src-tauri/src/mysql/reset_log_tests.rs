use super::tests::root;
use super::*;

// Task 5 parked item 3: a per-run marker means a failure's details never include a previous
// run's leftover output, even though reset.log is append-only across runs.
#[test]
fn reset_log_gets_a_per_run_marker_and_a_failure_only_tails_after_it() {
    let (tmp, paths, mut bins) = root();
    let log_path = paths.mysql_log_dir().join("reset.log");
    std::fs::create_dir_all(log_path.parent().unwrap()).unwrap();
    std::fs::write(&log_path, "old run output\n").unwrap();

    let mysqld = tmp.path().join("mysqld");
    std::fs::write(
        &mysqld,
        "#!/bin/sh\necho 'mysqld: [ERROR] Unable to lock ./ibdata1, error: 11' >&2\nexit 1\n",
    )
    .unwrap();
    crate::core::fsx::set_mode(&mysqld, 0o755).unwrap();
    bins.mysqld = mysqld;

    let err = reset_root_password(&bins, &paths, "8.4", "fresh").unwrap_err();
    let details = err.details.unwrap();
    assert!(!details.contains("old run output"), "{details}");
    assert!(details.contains("Unable to lock"), "{details}");

    let log = std::fs::read_to_string(&log_path).unwrap();
    assert!(
        log.starts_with("old run output\n"),
        "previous content is kept, not overwritten: {log}"
    );
    assert!(
        log.contains("=== StackPort root password reset "),
        "marker line present: {log}"
    );
}

// Final touch-up item 2 (New Breakage Minor 2): a run that itself writes more than
// LOG_TAIL_BYTES (8 KiB) of output after its marker must still surface the *end* of that
// run — the reason — not the run's own opening lines that a naive
// `read_tail(.., Some(offset), ..)` would return instead.
#[test]
fn reset_failed_details_are_the_tail_of_a_run_bigger_than_the_read_cap() {
    let (tmp, paths, mut bins) = root();
    let log_path = paths.mysql_log_dir().join("reset.log");
    std::fs::create_dir_all(log_path.parent().unwrap()).unwrap();
    std::fs::write(&log_path, "old run output, before this attempt's marker\n").unwrap();

    // Writes ~15.6 KiB of filler lines to --log-error (well past the 8 KiB cap), then
    // FINAL-REASON, then exits 1.
    let mysqld = tmp.path().join("mysqld-writes-a-lot-then-fails");
    std::fs::write(
        &mysqld,
        r#"#!/bin/sh
log=""
for a in "$@"; do case "$a" in --log-error=*) log="${a#--log-error=}";; esac; done
i=1
while [ "$i" -le 300 ]; do
  printf 'filler %03d 0123456789012345678901234567890123456789\n' "$i" >> "$log"
  i=$((i + 1))
done
printf 'FINAL-REASON\n' >> "$log"
exit 1
"#,
    )
    .unwrap();
    crate::core::fsx::set_mode(&mysqld, 0o755).unwrap();
    bins.mysqld = mysqld;

    let err = reset_root_password(&bins, &paths, "8.4", "fresh").unwrap_err();
    let details = err.details.unwrap();
    assert!(details.contains("FINAL-REASON"), "{details}");
    assert!(!details.contains("old run output"), "{details}");
    assert!(!details.contains("filler 001 "), "{details}");

    let log = std::fs::read_to_string(&log_path).unwrap();
    assert!(
        log.starts_with("old run output"),
        "previous content is kept, not overwritten: {log}"
    );
}

// Task 5 parked item 1: the reset.log tail an error carries can include the init-file text
// (a real syntax error echoes it into --log-error) — it must be redacted like any other.
#[test]
fn reset_root_password_redacts_the_password_from_the_reset_log_tail() {
    let (tmp, paths, mut bins) = root();
    let mysqld = tmp.path().join("mysqld-echoes-init-file");
    std::fs::write(
        &mysqld,
        "#!/bin/sh\ninit=\"\"\nlog=\"\"\nfor a in \"$@\"; do case \"$a\" in --init-file=*) init=\"${a#--init-file=}\";; --log-error=*) log=\"${a#--log-error=}\";; esac; done\ncat \"$init\" >> \"$log\"\nexit 1\n",
    )
    .unwrap();
    crate::core::fsx::set_mode(&mysqld, 0o755).unwrap();
    bins.mysqld = mysqld;

    let new = "sec'ret";
    let err = reset_root_password(&bins, &paths, "8.4", new).unwrap_err();
    let details = err.details.unwrap();
    assert!(!details.contains(new), "{details}");
    assert!(
        !details.contains(&crate::mysql::admin::escape_sql_literal(new)),
        "{details}"
    );
}

// Review Minor #10: mysqld echoes a failing `--init-file` statement — `ALTER USER …
// IDENTIFIED BY '<password>'` — into reset.log, and `reset_failed`'s hint sends the user
// straight to that file. The AppError copy was already redacted; the file it names was not.
#[test]
fn a_failed_reset_redacts_the_password_out_of_the_log_it_points_at() {
    let (tmp, paths, mut bins) = root();
    let mysqld = tmp.path().join("mysqld-echoes-init-file");
    std::fs::write(
        &mysqld,
        "#!/bin/sh\ninit=\"\"\nlog=\"\"\nfor a in \"$@\"; do case \"$a\" in --init-file=*) init=\"${a#--init-file=}\";; --log-error=*) log=\"${a#--log-error=}\";; esac; done\ncat \"$init\" >> \"$log\"\nexit 1\n",
    )
    .unwrap();
    crate::core::fsx::set_mode(&mysqld, 0o755).unwrap();
    bins.mysqld = mysqld;

    let new = "sec'retpw";
    let err = reset_root_password(&bins, &paths, "8.4", new).unwrap_err();
    assert!(!err.details.unwrap().contains(new));

    let log = std::fs::read_to_string(paths.mysql_log_dir().join("reset.log")).unwrap();
    assert!(!log.contains(new), "{log}");
    assert!(
        !log.contains(&crate::mysql::admin::escape_sql_literal(new)),
        "{log}"
    );
    assert!(log.contains("***"), "{log}");
    // The rest of the run is still readable — only the password is gone.
    assert!(log.contains("ALTER USER"), "{log}");
}
