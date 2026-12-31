//! End-to-end with real binaries: php.ini / php-fpm.conf / custom http.conf edits validated by
//! php, php-fpm and nginx inside a temp root, then applied to running services (Task 11).
//!
//! Shares the download cache with `tests/runtime_it.rs`
//! (`~/Library/Caches/stackport-it-downloads`) and uses different HTTP/HTTPS ports (18081/18444
//! vs. runtime_it's 18080/18443) so the two can run back to back without colliding. The HTTPS
//! port only has to be free: nginx is installed here (`configure_all` issues the built-in
//! `_default` certificate as a side effect), so `NginxRuntime::preflight` checks it even though
//! this test never talks HTTPS itself. A wildcard bind to 443 succeeds without root on macOS —
//! that is the premise of StackPort's rootless nginx, not something this test works around — so
//! the only reason to use a high port here is that a real listener may already hold 443 on the
//! development machine. Downloads real PHP / nginx-source archives from
//! the internet the first time (cached afterwards) and builds nginx from source, so it only
//! runs when `STACKPORT_IT=1` is set:
//!
//! ```text
//! STACKPORT_IT=1 cargo test --manifest-path src-tauri/Cargo.toml --test config_editing_it \
//!     -- --ignored --nocapture
//! ```
//!
//! Without `STACKPORT_IT=1` the test body returns immediately after printing a note; the
//! `#[ignore]` attribute also keeps a plain `cargo test` from running it at all (it is reported
//! as ignored).
use std::sync::Arc;
use std::time::Duration;

use stackport_lib::commands::reload_nginx_and_log;
use stackport_lib::core::config::{ConfigStore, NginxSettings};
use stackport_lib::core::errors::ErrorKind;
use stackport_lib::core::events::RecordingSink;
use stackport_lib::core::paths::{php_series, Paths};
use stackport_lib::core::state::{AppState, RuntimeCtx};
use stackport_lib::installer::manifest::Manifest;
use stackport_lib::nginx::editing::save_custom_http;
use stackport_lib::php::editing::{ini_path, php_binaries, save_ini, save_pool, save_settings};
use stackport_lib::php::ini::PhpIniSettings;
use stackport_lib::php::pool::FpmPoolSettings;
use stackport_lib::php::validate::{php_fpm_check, php_ini_check, php_modules};
use stackport_lib::services::configure::{
    apply_nginx_if_running, reload_php_if_running, save_nginx_settings,
};
use stackport_lib::services::nginx::{installed_nginx, NGINX_BIN};
use stackport_lib::services::registry::Registry;
use stackport_lib::services::runtime::ServiceState;

mod common;
use common::{install, it_enabled};

const HTTP_PORT: u16 = 18081;
const HTTPS_PORT: u16 = 18444;

/// The markers `php::validate::php_ini_check` scans a rejected candidate's output for. That
/// list is private to its module, so it is duplicated here (kept in sync by hand) to assert
/// that our negative-case candidate genuinely exercises the marker-based rejection documented
/// on `php_ini_check`, rather than merely a non-zero exit code.
const INI_PROBLEMS: [&str; 5] = [
    "syntax error",
    "Warning:",
    "PHP Warning",
    "Fatal error",
    "PHP Fatal",
];

// --- setup helpers, copied verbatim from `tests/runtime_it.rs` -----------------------------

async fn get(url: &str, host: Option<&str>) -> (u16, String) {
    let client = reqwest::Client::builder().build().unwrap();
    let mut req = client.get(url);
    if let Some(h) = host {
        req = req.header("Host", h);
    }
    let resp = req.send().await.expect("http");
    let status = resp.status().as_u16();
    (status, resp.text().await.unwrap_or_default())
}

#[ignore]
#[tokio::test(flavor = "multi_thread")]
async fn config_edits_are_validated_and_applied_to_running_services() {
    if !it_enabled() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path().join("root"));
    paths.ensure_layout().unwrap();
    // Reuse downloads across runs (and with `runtime_it`): a persistent folder outside the tempdir.
    common::link_download_cache(&paths);

    let config = Arc::new(ConfigStore::load_or_default(&paths).unwrap());
    config
        .update(|c| {
            c.ports.http = HTTP_PORT;
            c.ports.https = HTTPS_PORT;
        })
        .unwrap();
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
    // Grabbed now (available as soon as `set_runtime` has run, and stable for the rest of the
    // test), like `runtime_it`, so the cleanup below can stop whatever the scenario managed to
    // start even if it panics partway through.
    let sup = state.supervisor().unwrap();
    let ctx = state.install_ctx().unwrap();

    let manifest = Manifest::bundled().unwrap();
    let cacert = manifest.default_version("cacert").unwrap().version.clone();
    let php = manifest.default_version("php").unwrap().version.clone();
    let nginx = manifest.default_version("nginx").unwrap().version.clone();
    let series = "8.4";
    assert_eq!(
        php_series(&php),
        series,
        "manifest's default PHP series changed; update this test"
    );

    // The scenario runs on a spawned task so a panicking assertion is delivered as an
    // `Err(JoinError)` instead of unwinding straight through this function: that lets the
    // `stop_all` / port-free cleanup below run unconditionally, on both the happy path and a
    // failure, exactly like `runtime_it.rs`.
    let scenario = {
        let state = state.clone();
        let paths = paths.clone();
        let sup = sup.clone();
        let ctx = ctx.clone();
        tokio::spawn(async move {
            install(&state, "cacert", &cacert).await;
            install(&state, "php", &php).await;
            install(&state, "nginx", &nginx).await;

            let bins = php_binaries(&paths, series).unwrap();
            assert_eq!(bins.version, php);

            // --- php.ini: the rendered default validates against the real binary ---------
            php_ini_check(&bins.php, &ini_path(&paths, series)).unwrap();

            // --- php.ini: a broken candidate is rejected and leaves the file alone --------
            let before = std::fs::read_to_string(ini_path(&paths, series)).unwrap();
            let err = save_ini(&paths, &bins, series, "memory_limit = \"oops\n").unwrap_err();
            assert_eq!(err.kind, ErrorKind::ConfigInvalid, "{err:?}");
            assert_eq!(
                std::fs::read_to_string(ini_path(&paths, series)).unwrap(),
                before,
                "a rejected candidate must not touch the real php.ini"
            );
            let details = err.details.unwrap_or_default();
            assert!(
                INI_PROBLEMS.into_iter().any(|m| details.contains(m)),
                "php's own output did not contain any of php_ini_check's markers: {details}"
            );
            assert!(details.to_lowercase().contains("syntax"), "{details}");

            // --- php.ini: form save rewrites the managed key and backs up the previous file
            save_settings(
                &paths,
                &bins,
                series,
                &PhpIniSettings {
                    memory_limit: "1G".into(),
                    ..PhpIniSettings::default()
                },
            )
            .unwrap();
            assert!(std::fs::read_to_string(ini_path(&paths, series))
                .unwrap()
                .contains("memory_limit = 1G"));
            assert!(
                paths
                    .backups()
                    .join("php")
                    .join(series)
                    .read_dir()
                    .unwrap()
                    .count()
                    >= 1
            );
            assert!(php_modules(&bins.php)
                .unwrap()
                .iter()
                .any(|m| m == "mbstring"));

            // --- php-fpm.conf: the rendered default validates against the real binary ------
            php_fpm_check(
                &bins.php_fpm,
                &paths.php_config_dir(series).join("php-fpm.conf"),
                &ini_path(&paths, series),
                paths.root(),
            )
            .unwrap();
            // No pool the *form* can produce is rejected by real php-fpm beyond what
            // `validate_pool`'s range checks already catch before php-fpm ever runs (checked
            // by hand against a real static php-fpm 8.4 build outside this test: the default
            // pool, this round trip, `static` with max_children=1, `ondemand`, max_requests=0
            // and request_terminate_timeout=0 all pass `-t`) — so this only asserts the
            // documented valid round trip.
            save_pool(
                &paths,
                &bins,
                series,
                &FpmPoolSettings {
                    max_children: 20,
                    max_spare_servers: 6,
                    ..FpmPoolSettings::default()
                },
            )
            .unwrap();
            let fpm_after =
                std::fs::read_to_string(paths.php_config_dir(series).join("php-fpm.conf")).unwrap();
            assert!(fpm_after.contains("pm.max_children = 20"));
            assert!(fpm_after.contains("pm.max_spare_servers = 6"));

            // --- start php-fpm + nginx, then reload after the saves above ------------------
            for (id, r) in sup.start_all(false).await {
                r.unwrap_or_else(|e| panic!("{id}: {e:?}"));
            }
            assert!(reload_php_if_running(&sup, series).await.unwrap());

            // --- custom/http.conf: a broken candidate is rejected, a valid one is applied --
            let bin = installed_nginx(&paths).unwrap().path.join(NGINX_BIN);
            let custom = paths.nginx_config_dir().join("custom/http.conf");
            let custom_before = std::fs::read(&custom).unwrap();
            let err =
                save_custom_http(&paths, &bin, &NginxSettings::default(), "BROKEN;\n").unwrap_err();
            assert_eq!(err.kind, ErrorKind::ConfigInvalid);
            assert!(err
                .details
                .unwrap()
                .to_lowercase()
                .contains("unknown directive"));
            assert_eq!(
                std::fs::read(&custom).unwrap(),
                custom_before,
                "a rejected candidate must not touch the real custom/http.conf"
            );
            // `client_max_body_size` (like `worker_processes`, `gzip` and `keepalive_timeout`)
            // is already rendered into `nginx.conf` by the settings form
            // (`resources/templates/nginx/nginx.conf.j2`), so a custom directive here must be
            // one the template does not already emit — otherwise real nginx rejects it as a
            // duplicate directive in the same `http {}` context (found while writing this
            // test: see task-11-report.md).
            save_custom_http(
                &paths,
                &bin,
                &NginxSettings::default(),
                "client_body_buffer_size 16k;\n",
            )
            .unwrap();
            assert_eq!(
                std::fs::read_to_string(&custom).unwrap(),
                "client_body_buffer_size 16k;\n"
            );
            assert!(
                apply_nginx_if_running(&sup).await.unwrap(),
                "nginx is running here, so the saved custom/http.conf must reach it"
            );

            // --- nginx settings form: validated, persisted, re-rendered, then reloaded -----
            let out = save_nginx_settings(
                &ctx,
                Some(&bin),
                &NginxSettings {
                    worker_processes: 1,
                    gzip: false,
                    ..NginxSettings::default()
                },
            )
            .unwrap();
            assert!(out.output.contains("syntax is ok"), "{:?}", out.output);
            assert!(
                out.render_error.is_none(),
                "the re-render went through: {:?}",
                out.render_error
            );
            assert!(
                std::fs::read_to_string(paths.nginx_config_dir().join("nginx.conf"))
                    .unwrap()
                    .contains("worker_processes 1;")
            );
            assert!(
                apply_nginx_if_running(&sup).await.unwrap(),
                "nginx is running here, so the re-rendered nginx.conf must reach it"
            );
            // Item 7: the boolean the save *reports* to the frontend, not just the reload one
            // layer below it. `nginx_save_settings` is a `#[tauri::command]` taking a
            // `State<'_, AppState>` that only the Tauri runtime can build, so the assertion is
            // on the call its `finish` makes — `save_signal(None, Ok(reloaded))` hands this
            // value straight through to `NginxSaveResult.reloaded`.
            assert!(
                reload_nginx_and_log(&state, "the nginx settings save")
                    .await
                    .unwrap(),
                "a save made while nginx runs must report reloaded = true"
            );

            let (status, body) = get(&format!("http://127.0.0.1:{HTTP_PORT}/"), None).await;
            assert_eq!(status, 200);
            assert!(body.contains("StackPort"), "landing page: {body}");
        })
    };
    let outcome = scenario.await;

    // Unconditional cleanup + its own verification, whether or not the scenario above passed,
    // so a failed assertion never leaves nginx/php-fpm running under the temp root.
    sup.stop_all().await;
    assert!(sup.list().iter().all(|s| s.state == ServiceState::Stopped));
    assert!(!paths.service_pid_file("nginx").exists());
    assert!(!paths.service_pid_file(&format!("php-{series}")).exists());
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(stackport_lib::process::ports::tcp_port_free(HTTP_PORT));
    assert!(stackport_lib::process::ports::tcp_port_free(HTTPS_PORT));

    // Re-raise the scenario's panic (assertion message, validator output and all) now that
    // cleanup has run.
    if let Err(e) = outcome {
        std::panic::resume_unwind(e.into_panic());
    }
}
