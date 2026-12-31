use super::tests::root;
use super::*;
use crate::mysql::admin_sql::DATABASES_SQL;

#[test]
fn clients_get_a_0600_defaults_file_and_sql_on_stdin_never_argv() {
    let (tmp, paths, bins) = root();
    let dbs = databases(&bins, &paths, "8.4", "p@ss'w\"rd").unwrap();
    assert_eq!(dbs.len(), 5);
    assert_eq!(
        dbs[0],
        DatabaseInfo {
            name: "acmestore".into(),
            size_mb: 12.5,
            system: false
        }
    );
    assert!(dbs.iter().any(|d| d.name == "mysql" && d.system));
    let argv = std::fs::read_to_string(tmp.path().join("mysql-argv.txt")).unwrap();
    assert!(
        argv.contains("--defaults-file=")
            && argv.contains("--batch")
            && argv.contains("--skip-column-names")
    );
    // Token-wise, not substring-wise: `--no-login-paths` legitimately contains "-p".
    assert!(
        !argv.contains("p@ss"),
        "no password on the command line: {argv}"
    );
    assert!(
        !argv.split_whitespace().any(|a| a.starts_with("-p")),
        "no -p switch at all: {argv}"
    );
    let sql = std::fs::read_to_string(tmp.path().join("mysql-sql.txt")).unwrap();
    assert!(sql.contains("information_schema.schemata"));
    // The defaults file really was 0600 and really did carry the password/socket, as seen
    // by the client process itself (not just re-derived from our own code afterwards).
    let defaults_seen = std::fs::read_to_string(tmp.path().join("defaults-seen.cnf")).unwrap();
    assert!(defaults_seen.contains("password = \"p@ss'w\\\"rd\""));
    assert!(defaults_seen.contains("protocol = SOCKET"));
    assert!(defaults_seen.contains(&format!("socket = {}", paths.mysql_sock().display())));
    let mode = std::fs::read_to_string(tmp.path().join("defaults-mode.txt")).unwrap();
    assert_eq!(mode.trim(), "600");
    // ... and it is gone now.
    let leftovers: Vec<_> = std::fs::read_dir(paths.mysql_tmp_dir())
        .map(|d| d.flatten().collect())
        .unwrap_or_default();
    assert!(
        leftovers.is_empty(),
        "client defaults files must be removed: {leftovers:?}"
    );
}

#[test]
fn run_sql_still_surfaces_the_real_error_when_the_client_exits_before_reading_stdin() {
    let (tmp, paths, mut bins) = root();
    // Never reads stdin at all — closes it immediately on exit, which can make our write
    // fail with a broken pipe. The real reason (on stderr) must still reach `details`.
    let mysql = tmp.path().join("mysql-fails-fast");
    std::fs::write(
        &mysql,
        "#!/bin/sh\necho 'ERROR 1045 (28000): Access denied for user (using password: YES)' >&2\nexit 1\n",
    )
    .unwrap();
    crate::core::fsx::set_mode(&mysql, 0o755).unwrap();
    bins.mysql = mysql;
    let err = databases(&bins, &paths, "8.4", "wrong").unwrap_err();
    assert_eq!(err.kind, crate::core::errors::ErrorKind::ProcessFailed);
    assert!(err.details.unwrap().contains("Access denied"));
}

#[test]
fn create_and_drop_guard_names_and_system_databases() {
    let (tmp, paths, bins) = root();
    assert_eq!(
        create_database(&bins, &paths, "8.4", "", "bad name")
            .unwrap_err()
            .kind,
        crate::core::errors::ErrorKind::InvalidInput
    );
    let err = create_database(&bins, &paths, "8.4", "", "mysql").unwrap_err();
    assert_eq!(err.kind, crate::core::errors::ErrorKind::InvalidInput);
    assert_eq!(err.message, "Sistem veritabanı adı kullanılamaz");
    let err = drop_database(&bins, &paths, "8.4", "", "sys").unwrap_err();
    assert_eq!(err.kind, crate::core::errors::ErrorKind::InvalidInput);
    assert_eq!(err.message, "Sistem veritabanları silinemez");
    create_database(&bins, &paths, "8.4", "", "shop_2026").unwrap();
    drop_database(&bins, &paths, "8.4", "", "shop_2026").unwrap();
    let sql = std::fs::read_to_string(tmp.path().join("mysql-sql.txt")).unwrap();
    assert!(sql
        .contains("CREATE DATABASE `shop_2026` CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_ai_ci"));
    assert!(sql.contains("DROP DATABASE `shop_2026`"));
    let err = create_database(&bins, &paths, "8.4", "", "FAIL_db").unwrap_err();
    assert_eq!(err.kind, crate::core::errors::ErrorKind::ProcessFailed);
    assert!(err.details.unwrap().contains("Access denied"));
}

#[test]
fn databases_sql_forces_fresh_table_statistics_in_the_same_batch() {
    assert!(DATABASES_SQL.starts_with("SET SESSION information_schema_stats_expiry = 0; "));
    assert!(DATABASES_SQL.contains("information_schema.schemata"));
}

// --- Plan 07 Task 4 --------------------------------------------------------------------

/// Every batch the fake `mysql` binary recorded, split on the `---` separator it writes.
fn recorded_batches(dir: &std::path::Path) -> Vec<String> {
    std::fs::read_to_string(dir.join("mysql-sql.txt"))
        .unwrap_or_default()
        .split("\n---\n")
        .map(str::to_string)
        .filter(|b| !b.trim().is_empty())
        .collect()
}

// Item 2: a `sql-mode` line in my.cnf could set NO_BACKSLASH_ESCAPES on the server, and then
// `escape_sql_literal`'s `\'` would no longer be an escape at all — the literal would end
// early and the statement would mean something else. Pinning the session's sql_mode as the
// first statement of every batch makes that impossible whatever the file says.
#[test]
fn every_batch_carries_the_sql_mode_prefix() {
    let (tmp, paths, bins) = root();
    databases(&bins, &paths, "8.4", "").unwrap();
    create_database(&bins, &paths, "8.4", "", "shop_2026").unwrap();
    drop_database(&bins, &paths, "8.4", "", "shop_2026").unwrap();
    change_root_password(&bins, &paths, "8.4", "", "s3cretpw").unwrap();

    let batches = recorded_batches(tmp.path());
    assert_eq!(batches.len(), 4, "{batches:?}");
    for batch in &batches {
        assert!(
            batch.starts_with(SQL_MODE_PREFIX.trim_end()),
            "batch does not start with the sql_mode prefix: {batch}"
        );
    }
}

// Item 3: a client that never answers must not hang a command forever. The runner kills it at
// `CLIENT_TIMEOUT` and the error the user sees says so in Turkish.
#[test]
fn a_client_call_that_never_returns_fails_as_timeout_with_the_turkish_message() {
    use crate::process::cmd::fake::FakeRunner;
    let (_tmp, paths, bins) = root();
    let fake = FakeRunner::new(vec![Err(AppError::new(
        ErrorKind::Timeout,
        "mysql zamanında yanıt vermedi",
    ))]);

    let err = run_sql_with(&fake, &bins, &paths, "8.4", "", "SELECT 1;").unwrap_err();

    assert_eq!(err.kind, ErrorKind::Timeout);
    assert_eq!(err.message, "MySQL yanıt vermedi (20 sn)");
    assert_eq!(
        err.hint.as_deref(),
        Some("MySQL çalışıyor mu? Loglar ekranındaki MySQL hata logunu kontrol et.")
    );
    assert_eq!(CLIENT_TIMEOUT, std::time::Duration::from_secs(20));
}

// Item 2, from the caller's side: a database name is guarded and back-quoted before it can
// reach a statement, and the batch that carries it pins `sql_mode` first — so a server that
// was configured with NO_BACKSLASH_ESCAPES still reads the statement the way we wrote it.
#[test]
fn a_database_name_is_escaped_and_a_no_backslash_escapes_server_cannot_change_that() {
    let (tmp, paths, bins) = root();
    // Anything that could break out of the backticks is refused before a client is spawned.
    for bad in ["a`b", "a'b", "a\\b", "a;drop", "a b"] {
        assert_eq!(
            create_database(&bins, &paths, "8.4", "", bad)
                .unwrap_err()
                .kind,
            ErrorKind::InvalidInput,
            "{bad}"
        );
    }
    assert!(
        !tmp.path().join("mysql-sql.txt").exists(),
        "no client was run"
    );

    create_database(&bins, &paths, "8.4", "", "shop_2026").unwrap();
    let batch = recorded_batches(tmp.path()).remove(0);
    assert!(batch.starts_with(SQL_MODE_PREFIX.trim_end()), "{batch}");
    assert!(batch.contains("CREATE DATABASE `shop_2026`"), "{batch}");
    // The literal escaping the prefix protects: a `'` becomes `\'`, which only means "a quote"
    // while NO_BACKSLASH_ESCAPES is off — which the prefix guarantees.
    assert_eq!(escape_sql_literal("it's \\ tricky"), "it\\'s \\\\ tricky");
    assert!(SQL_MODE_PREFIX.contains("sql_mode"));
}
