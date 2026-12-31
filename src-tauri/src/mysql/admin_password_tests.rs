use super::tests::root;
use super::*;

#[test]
fn change_root_password_alters_both_accounts_with_an_escaped_literal() {
    let (tmp, paths, bins) = root();
    change_root_password(&bins, &paths, "8.4", "old", "n'ew\\").unwrap();
    let sql = std::fs::read_to_string(tmp.path().join("mysql-sql.txt")).unwrap();
    assert!(
        sql.contains("CREATE USER IF NOT EXISTS 'root'@'127.0.0.1' IDENTIFIED BY 'n\\'ew\\\\';")
    );
    assert!(sql.contains("GRANT ALL PRIVILEGES ON *.* TO 'root'@'127.0.0.1' WITH GRANT OPTION;"));
    assert!(sql.contains("ALTER USER 'root'@'localhost' IDENTIFIED BY 'n\\'ew\\\\';"));
    assert!(sql.contains("ALTER USER 'root'@'127.0.0.1' IDENTIFIED BY 'n\\'ew\\\\';"));
    assert!(sql.contains("FLUSH PRIVILEGES;"));
    // Task 5 parked item 4: the five statements must appear in this exact order — the
    // 127.0.0.1 account has to exist (CREATE) and be usable (GRANT) before either ALTER
    // runs, and FLUSH comes last.
    let create_pos = sql
        .find("CREATE USER IF NOT EXISTS")
        .expect("CREATE present");
    let grant_pos = sql.find("GRANT ALL PRIVILEGES").expect("GRANT present");
    let alter_localhost_pos = sql
        .find("ALTER USER 'root'@'localhost'")
        .expect("ALTER localhost present");
    let alter_127_pos = sql
        .find("ALTER USER 'root'@'127.0.0.1'")
        .expect("ALTER 127.0.0.1 present");
    let flush_pos = sql.find("FLUSH PRIVILEGES").expect("FLUSH present");
    assert!(create_pos < grant_pos, "CREATE must come before GRANT");
    assert!(
        grant_pos < alter_localhost_pos,
        "GRANT must come before ALTER localhost"
    );
    assert!(
        alter_localhost_pos < alter_127_pos,
        "ALTER localhost must come before ALTER 127.0.0.1"
    );
    assert!(
        alter_127_pos < flush_pos,
        "ALTER 127.0.0.1 must come before FLUSH"
    );
    let argv = std::fs::read_to_string(tmp.path().join("mysql-argv.txt")).unwrap();
    // Strip the tmp dir prefix before checking: on macOS it sits under `/var/folders/...`,
    // and "folders" itself contains "old" — an incidental collision with the OS's own tmp
    // path, not a password leak. What must never appear is the password in anything
    // StackPort put on the command line, i.e. the part of argv after that prefix.
    let argv_payload = argv.replace(&tmp.path().display().to_string(), "");
    assert!(!argv_payload.contains("old") && !argv_payload.contains("new"));
}

// Task 5 parked item 1: a syntax error echoes the failing statement — which carries the new
// password — back on stderr; `change_root_password` must redact it before it reaches
// `AppError.details` (and the UI).
#[test]
fn change_root_password_redacts_the_new_password_from_a_failing_statements_error() {
    let (tmp, paths, mut bins) = root();
    // Stands in for a real syntax error that echoes the offending SQL back: copies stdin to
    // stderr and fails.
    let mysql = tmp.path().join("mysql-echoes-stdin");
    std::fs::write(&mysql, "#!/bin/sh\ncat >&2\nexit 1\n").unwrap();
    crate::core::fsx::set_mode(&mysql, 0o755).unwrap();
    bins.mysql = mysql;
    let new = "sec'ret";
    let err = change_root_password(&bins, &paths, "8.4", "old", new).unwrap_err();
    let details = err.details.unwrap();
    assert!(!details.contains(new), "{details}");
    assert!(!details.contains(&escape_sql_literal(new)), "{details}");
    assert!(details.contains("***"));
}

#[test]
fn env_snippet_quotes_a_password_that_needs_it() {
    // Space and a literal `"` both force quoting; the inner `"` is escaped.
    assert!(env_snippet(3306, "p@ss \"x\"").ends_with("DB_PASSWORD=\"p@ss \\\"x\\\"\"\n"));
    // `#` alone forces quoting too (a bare `#` would start a .env comment).
    assert!(env_snippet(3306, "p#w").ends_with("DB_PASSWORD=\"p#w\"\n"));
}

// Item 9 / the empty-password edge case: a freshly initialized datadir has an *empty* root
// password. `-p` with an empty value makes the client prompt on the terminal and hang
// forever, so the password only ever travels through the `[client]` defaults file — and argv
// must carry no `-p` at all.
#[test]
fn an_empty_current_password_authenticates_against_a_fresh_install() {
    use crate::process::cmd::fake::{ok, FakeRunner};
    let (tmp, paths, bins) = root();

    databases(&bins, &paths, "8.4", "").unwrap();

    let defaults_seen = std::fs::read_to_string(tmp.path().join("defaults-seen.cnf")).unwrap();
    assert!(
        defaults_seen.contains("password = \"\""),
        "an empty password still goes through the defaults file: {defaults_seen}"
    );
    let argv = std::fs::read_to_string(tmp.path().join("mysql-argv.txt")).unwrap();
    assert!(
        !argv.split_whitespace().any(|a| a.starts_with("-p")),
        "no -p on the command line: {argv}"
    );

    // Same through the seam, where the argv can be asserted element by element.
    let fake = FakeRunner::new(vec![ok("")]);
    run_sql_with(&fake, &bins, &paths, "8.4", "", "SELECT 1;").unwrap();
    let args = fake.calls()[0].args.clone();
    assert!(
        !args.iter().any(|a| a == "-p" || a.starts_with("-p")),
        "{args:?}"
    );
    assert!(args.iter().any(|a| a.starts_with("--defaults-file=")));
}
