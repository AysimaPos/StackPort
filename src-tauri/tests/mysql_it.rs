//! Real MySQL 8.4.13 under a short temp root: install (cached tarball) → initialize → start under
//! the supervisor → connect over TCP as root@127.0.0.1 → databases → password change → my.cnf
//! save + restart → password reset while stopped → a rejected `lower_case_table_names` change,
//! live and via a hand-edited file (proving the supervisor tails mysqld's own error log for the
//! failure reason) → stop. Unix socket paths are limited to 103 bytes, so the root lives directly
//! under `/tmp` (`/tmp/sp-mysql-it-<pid>`), never in `tempfile::tempdir()` (whose macOS
//! `/var/folders/...` paths are already too long once `/run/mysql.sock` is appended).
//!
//! Shares the download cache with `tests/runtime_it.rs`/`tests/config_editing_it.rs`
//! (`~/Library/Caches/stackport-it-downloads`), where the MySQL tarball is already present, so
//! this test never touches the network. Only runs when `STACKPORT_IT=1` is set:
//!
//! ```text
//! STACKPORT_IT=1 cargo test --manifest-path src-tauri/Cargo.toml --test mysql_it \
//!     -- --ignored --nocapture
//! ```
//!
//! Without `STACKPORT_IT=1` the test body returns immediately after printing a note; the
//! `#[ignore]` attribute also keeps a plain `cargo test` from running it at all (it is reported
//! as ignored).
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use stackport_lib::core::config::ConfigStore;
use stackport_lib::core::errors::ErrorKind;
use stackport_lib::core::events::RecordingSink;
use stackport_lib::core::paths::Paths;
use stackport_lib::core::state::{AppState, RuntimeCtx};
use stackport_lib::installer::manifest::Manifest;
use stackport_lib::installer::remove::remove_replaced;
use stackport_lib::mysql::admin::{
    bins_for, change_root_password, create_database, databases, drop_database, ping,
    reset_root_password,
};
use stackport_lib::mysql::cnf::MysqlSettings;
use stackport_lib::mysql::editing::{read_cnf, save_cnf, save_settings};
use stackport_lib::services::mysql::installed_mysql;
use stackport_lib::services::registry::Registry;
use stackport_lib::services::runtime::ServiceState;

mod common;
use common::{install, it_enabled};

/// Rendered into `my.cnf` (via `AppConfig.ports.mysql`, set before installing) and used by the
/// supervisor's TCP health check and every client connection this test makes.
const PORT: u16 = 13307;
const SERIES: &str = "8.4";
const SERVICE_ID: &str = "mysql-8.4";

// --- setup helper, copied from `tests/runtime_it.rs` ---------------------------------------
/// A real `mysql` client over TCP (`--protocol=TCP -h127.0.0.1 -P<port>`) — the way an external
/// Laravel `.env` would connect, never through the socket/`--defaults-file` the model layer's
/// own clients use. `env_clear()` + a minimal `PATH`, like every other StackPort-spawned client.
fn mysql_tcp(mysql_bin: &Path, port: u16, password: Option<&str>, sql: &str) -> (bool, String) {
    let mut cmd = Command::new(mysql_bin);
    cmd.arg("--protocol=TCP")
        .arg("-h127.0.0.1")
        .arg(format!("-P{port}"))
        .arg("-uroot");
    if let Some(pw) = password {
        cmd.arg(format!("-p{pw}"));
    }
    cmd.args(["--batch", "--skip-column-names", "-e", sql])
        .env_clear()
        .env("PATH", "/usr/bin:/bin");
    let out = cmd.output().expect("mysql TCP client could not be spawned");
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.success(), combined)
}

#[ignore]
#[tokio::test(flavor = "multi_thread")]
async fn mysql_install_supervise_admin_and_cnf_flows_with_the_real_server() {
    if !it_enabled() {
        return;
    }

    // Unix socket paths are limited to 103 bytes (`run/mysql.sock` under the root), so the root
    // lives directly under `/tmp` instead of `tempfile::tempdir()`.
    let root = PathBuf::from(format!("/tmp/sp-mysql-it-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("create test root");
    let paths = Paths::new(&root);
    paths.ensure_layout().unwrap();
    // Reuse the tarball already cached for these integration tests: a persistent folder outside
    // this (non-tempfile) root, same trick as `runtime_it.rs`/`config_editing_it.rs`.
    common::link_download_cache(&paths);

    let config = Arc::new(ConfigStore::load_or_default(&paths).unwrap());
    config.update(|c| c.ports.mysql = PORT).unwrap();
    let sink = Arc::new(RecordingSink::default());
    let state = Arc::new(AppState::new(
        sink,
        Arc::new(Manifest::bundled().unwrap()),
        Arc::new(Registry::default_registry()),
        stackport_lib::installer::download::http_client().unwrap(),
    ));
    state.set_runtime(RuntimeCtx {
        paths: paths.clone(),
        config: config.clone(),
    });
    // Grabbed now, like the sibling IT tests, so the cleanup below can stop whatever the
    // scenario managed to start even if it panics partway through.
    let sup = state.supervisor().unwrap();

    // The scenario runs on a spawned task so a panicking assertion is delivered as an
    // `Err(JoinError)` instead of unwinding straight through this function: that lets the
    // `stop_all` / port-free / root-removal cleanup below run unconditionally, on both the
    // happy path and a failure, exactly like `runtime_it.rs`/`config_editing_it.rs`.
    let scenario = {
        let state = state.clone();
        let paths = paths.clone();
        let sup = sup.clone();
        tokio::spawn(async move {
            // --- Step 1: install from the cached tarball ------------------------------------
            install(&state, "mysql", "8.4.13").await;
            assert!(paths.mysql_data_dir(SERIES).join("mysql.ibd").exists());
            assert!(paths.mysql_cnf(SERIES).exists());
            assert!(paths.bin().join("mysql").exists());

            let installed = installed_mysql(&paths).expect("mysql installed");
            assert_eq!(installed.version, "8.4.13");
            let bins = bins_for(&installed.path);

            // The supervisor's slot map was built (empty of mysql) before this install; a
            // freshly installed runtime only appears in it after a `refresh()`.
            sup.refresh();

            // --- Step 2: start, ping, databases, create, TCP account proof ------------------
            let status = sup.start(SERVICE_ID).await.unwrap();
            assert_eq!(status.state, ServiceState::Running);
            assert!(ping(&bins, &paths, SERIES, ""));

            let dbs = databases(&bins, &paths, SERIES, "").unwrap();
            assert!(dbs.iter().any(|d| d.name == "mysql" && d.system));
            assert!(dbs.iter().any(|d| d.name == "sys" && d.system));

            create_database(&bins, &paths, SERIES, "", "it_db").unwrap();
            let dbs = databases(&bins, &paths, SERIES, "").unwrap();
            assert!(dbs.iter().any(|d| d.name == "it_db" && !d.system));

            let (ok, out) = mysql_tcp(&bins.mysql, PORT, None, "select current_user()");
            assert!(ok, "TCP as root@127.0.0.1 (no password): {out}");
            assert!(out.contains("root@127.0.0.1"), "{out}");

            // --- Step 3: change the root password --------------------------------------------
            change_root_password(&bins, &paths, SERIES, "", "s3cret").unwrap();
            assert!(databases(&bins, &paths, SERIES, "s3cret").is_ok());
            assert!(databases(&bins, &paths, SERIES, "").is_err());
            let (ok, out) = mysql_tcp(&bins.mysql, PORT, Some("s3cret"), "select current_user()");
            assert!(ok, "TCP with the new password: {out}");
            assert!(out.contains("root@127.0.0.1"), "{out}");

            // --- Step 4: my.cnf form save + restart, then a rejected raw edit ---------------
            let settings = MysqlSettings {
                max_connections: 80,
                ..MysqlSettings::default()
            };
            save_settings(&paths, &bins.mysqld, SERIES, PORT, &settings).unwrap();
            let status = sup.restart(SERVICE_ID).await.unwrap();
            assert_eq!(status.state, ServiceState::Running);
            let (ok, out) = mysql_tcp(
                &bins.mysql,
                PORT,
                Some("s3cret"),
                "SHOW VARIABLES LIKE 'max_connections'",
            );
            assert!(ok, "{out}");
            // Not `out.trim()` as a whole: authenticating with `-p<password>` makes the real
            // client print "Using a password on the command line interface can be insecure." to
            // stderr on every call (verified against 8.4.11), which `mysql_tcp` folds into the
            // same string. The variable/value line itself is still pinned exactly.
            let result_line = out
                .lines()
                .find(|l| l.starts_with("max_connections"))
                .unwrap_or_default();
            assert_eq!(result_line, "max_connections\t80", "{out}");

            let before = read_cnf(&paths, SERIES).unwrap();
            let err = save_cnf(&paths, &bins.mysqld, SERIES, "[mysqld\nBROKEN").unwrap_err();
            assert_eq!(err.kind, ErrorKind::ConfigInvalid);
            assert_eq!(read_cnf(&paths, SERIES).unwrap(), before);

            // The version an update left behind goes while the server runs: same process, same
            // data, and my.cnf is not even touched (which would ask the user for a restart).
            let left_behind = paths.service_dir("mysql", "8.4.12");
            let copied = Command::new("/bin/cp")
                .arg("-cR")
                .args([&installed.path, &left_behind])
                .status()
                .unwrap();
            assert!(copied.success());
            let cnf_written = || {
                std::fs::metadata(paths.mysql_cnf(SERIES))
                    .unwrap()
                    .modified()
            };
            let (pid, written) = (status.pid, cnf_written().unwrap());
            remove_replaced(&state).await.unwrap();
            assert!(!left_behind.exists());
            assert_eq!(sup.status(SERVICE_ID).unwrap().pid, pid);
            assert_eq!(cnf_written().unwrap(), written);
            assert!(databases(&bins, &paths, SERIES, "s3cret").is_ok());

            // --- Step 5: stop, reset the root password, start, drop the test database -------
            sup.stop(SERVICE_ID).await.unwrap();
            reset_root_password(&bins, &paths, SERIES, "").unwrap();
            let status = sup.start(SERVICE_ID).await.unwrap();
            assert_eq!(status.state, ServiceState::Running);
            assert!(databases(&bins, &paths, SERIES, "").is_ok());
            // phpMyAdmin and Laravel both connect over TCP as this exact account, so the reset
            // must be provable from the same client the model layer's own helpers bypass.
            let (ok, out) = mysql_tcp(&bins.mysql, PORT, None, "select current_user()");
            assert!(
                ok,
                "TCP as root@127.0.0.1 after the reset (no password): {out}"
            );
            assert!(out.contains("root@127.0.0.1"), "{out}");
            drop_database(&bins, &paths, SERIES, "", "it_db").unwrap();

            // --- Step 6: the lower_case_table_names lock (M3) and failure diagnostics (I1),
            // proven against the real server --------------------------------------------------
            let status = sup.stop(SERVICE_ID).await.unwrap();
            assert_eq!(status.state, ServiceState::Stopped);
            let original = read_cnf(&paths, SERIES).unwrap();

            // `save_cnf` must refuse this on its own: mysqld's `--validate-config` does not
            // catch a changed `lower_case_table_names` (verified by hand against 8.4.11; see
            // `mysql::editing`'s unit tests), so this is the model layer's own lock, not a proxy
            // for mysqld's.
            let candidate =
                original.replace("lower_case_table_names = 2", "lower_case_table_names = 1");
            assert_ne!(
                candidate, original,
                "the replacement must actually change the live my.cnf"
            );
            let err = save_cnf(&paths, &bins.mysqld, SERIES, &candidate).unwrap_err();
            assert_eq!(err.kind, ErrorKind::ConfigInvalid);
            assert_eq!(read_cnf(&paths, SERIES).unwrap(), original);

            // Simulate a hand edit made outside the app (a text editor, not `save_cnf`): the
            // supervisor's own preflight (`mysqld --validate-config`) does not catch this
            // either, so mysqld only discovers the mismatch once it opens the data dictionary,
            // fails, and exits — writing the reason only to `mysql-error.log`, never to the
            // redirected stdout/stderr that `failure_logs` falls back to. This is what proves
            // the supervisor now tails the runtime's `diagnostics_log`.
            std::fs::write(paths.mysql_cnf(SERIES), &candidate).unwrap();
            let start_result = sup.start(SERVICE_ID).await;
            // The assertions below run inside `catch_unwind` so that, whatever they find, the
            // hand-edited my.cnf is restored and mysqld is running again before this step ends
            // — otherwise a failed assertion here would leave the live my.cnf corrupted and the
            // `mysql-8.4` slot stuck `Failed`, which the unconditional cleanup below does not
            // stop (it only stops what is running) and would then fail its own
            // all-slots-Stopped assertion, masking the real failure.
            let details_check = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let err = match &start_result {
                    Err(e) => e,
                    Ok(status) => panic!(
                        "start must fail while lower_case_table_names disagrees with the data directory, got {status:?}"
                    ),
                };
                let details = err.details.as_deref().unwrap_or("");
                println!(
                    "--- mysql-8.4 start failure details (lower_case_table_names mismatch) ---\n{details}\n---"
                );
                assert!(
                    details.contains("lower_case_table_names"),
                    "expected the tailed mysql-error.log to mention lower_case_table_names: {details}"
                );
            }));

            // Restore through `save_cnf`, whether or not the assertions above passed: this is
            // the final-touchup item 1 repair path (candidate back at the default `2`, live
            // file still broken to `1`), proven here against the real `mysqld
            // --validate-config`, not just the fake binaries the unit tests use. A `save_cnf`
            // that unexpectedly refuses the repair still gets a direct-write fallback before
            // this fails, so Step 7's cleanup below is never left looking at a live my.cnf that
            // still disagrees with the data dictionary.
            if let Err(e) = save_cnf(&paths, &bins.mysqld, SERIES, &original) {
                std::fs::write(paths.mysql_cnf(SERIES), &original).unwrap();
                panic!(
                    "save_cnf must accept repairing lower_case_table_names back to the default: {e:?}"
                );
            }
            assert_eq!(read_cnf(&paths, SERIES).unwrap(), original);
            let status = sup.start(SERVICE_ID).await.unwrap();
            assert_eq!(status.state, ServiceState::Running);
            assert!(databases(&bins, &paths, SERIES, "").is_ok());

            if let Err(payload) = details_check {
                std::panic::resume_unwind(payload);
            }
        })
    };
    let outcome = scenario.await;

    // --- Step 7: unconditional cleanup + its own verification, whether or not the scenario
    // above passed, so a failed assertion never leaves mysqld running under the temp root and
    // the short-lived `/tmp` root is always removed.
    sup.stop_all().await;
    assert!(!paths.service_pid_file(SERVICE_ID).exists());
    assert!(sup.list().iter().all(|s| s.state == ServiceState::Stopped));
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(stackport_lib::process::ports::tcp_port_free(PORT));
    let _ = std::fs::remove_dir_all(&root);

    // Re-raise the scenario's panic (assertion message, client output and all) now that
    // cleanup has run.
    if let Err(e) = outcome {
        std::panic::resume_unwind(e.into_panic());
    }
}
