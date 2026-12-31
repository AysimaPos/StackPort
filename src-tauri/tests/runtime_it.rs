//! Headless end-to-end verification of the runtime: installs the CA bundle, PHP, nginx (built
//! from source) and phpMyAdmin into a temp root, runs php-fpm + nginx under the supervisor,
//! fetches pages over real HTTP, then stops everything (Task 15).
//!
//! Downloads real PHP / nginx-source / phpMyAdmin archives from the internet — cached across
//! runs under `~/Library/Caches/stackport-it-downloads` so a re-run hits the cache instead of
//! re-downloading — and builds nginx from source (a couple of minutes on an M1), so it only
//! runs when `STACKPORT_IT=1` is set:
//!
//! ```text
//! STACKPORT_IT=1 cargo test --manifest-path src-tauri/Cargo.toml --test runtime_it \
//!     -- --ignored --nocapture
//! ```
//!
//! Without `STACKPORT_IT=1` the test body returns immediately after printing a note; the
//! `#[ignore]` attribute also keeps a plain `cargo test` from running it at all (it is
//! reported as ignored).
use std::sync::Arc;
use std::time::Duration;

use stackport_lib::core::config::ConfigStore;
use stackport_lib::core::events::RecordingSink;
use stackport_lib::core::paths::Paths;
use stackport_lib::core::state::{AppState, RuntimeCtx};
use stackport_lib::installer::manifest::Manifest;
use stackport_lib::installer::remove::uninstall_package;
use stackport_lib::services::configure::configure_all;
use stackport_lib::services::registry::Registry;
use stackport_lib::services::runtime::ServiceState;

mod common;
use common::{install, it_enabled};

const HTTP_PORT: u16 = 18080;
const HTTPS_PORT: u16 = 18443;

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
async fn services_run_and_serve_pages() {
    if !it_enabled() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path().join("root"));
    paths.ensure_layout().unwrap();
    // Reuse downloads across runs: cache/downloads -> a persistent folder outside the tempdir.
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
    // test: nothing here calls `set_runtime` again) so the cleanup below can stop whatever the
    // scenario managed to start even if it panics partway through.
    let sup = state.supervisor().unwrap();

    let manifest = Manifest::bundled().unwrap();
    let cacert = manifest.default_version("cacert").unwrap().version.clone();
    let php = manifest.default_version("php").unwrap().version.clone();
    let nginx = manifest.default_version("nginx").unwrap().version.clone();
    let pma = manifest
        .default_version("phpmyadmin")
        .unwrap()
        .version
        .clone();

    // The scenario runs on a spawned task so a panicking assertion is delivered as an
    // `Err(JoinError)` instead of unwinding straight through this function: that lets the
    // `stop_all` / port-free cleanup below run unconditionally, on both the happy path and a
    // failure, without the reentrant-runtime problem a `Drop` guard would hit here (this test
    // body already runs on a tokio worker thread, so a guard could not do
    // `Runtime::new().block_on(..)` directly to await an async stop).
    let scenario = {
        let state = state.clone();
        let paths = paths.clone();
        let sup = sup.clone();
        tokio::spawn(async move {
            install(&state, "cacert", &cacert).await;
            install(&state, "php", &php).await;
            install(&state, "nginx", &nginx).await;
            install(&state, "phpmyadmin", &pma).await;

            let results = sup.start_all(false).await;
            for (id, r) in &results {
                assert!(r.is_ok(), "{id}: {:?}", r.as_ref().err());
            }
            let list = sup.list();
            let running: Vec<&str> = list
                .iter()
                .filter(|s| s.state == ServiceState::Running)
                .map(|s| s.id.as_str())
                .collect();
            assert!(
                running.contains(&"nginx") && running.iter().any(|id| id.starts_with("php-")),
                "{list:?}"
            );
            assert!(paths
                .php_sock(&stackport_lib::core::paths::php_series(&php))
                .exists());

            let (status, body) = get(&format!("http://127.0.0.1:{HTTP_PORT}/"), None).await;
            assert_eq!(status, 200);
            assert!(body.contains("StackPort"), "landing page: {body}");

            let (status, body) = get(
                &format!("http://127.0.0.1:{HTTP_PORT}/index.php"),
                Some("phpmyadmin.localhost"),
            )
            .await;
            assert_eq!(status, 200, "phpMyAdmin through php-fpm: {body}");
            assert!(
                body.contains("phpMyAdmin"),
                "phpMyAdmin markup expected: {}",
                &body[..body.len().min(500)]
            );

            // A set root password switches phpMyAdmin to its own login form (auth_type cookie)
            // and never lands in config.inc.php; clearing it brings the automatic login back.
            let ctx = state.install_ctx().unwrap();
            ctx.config
                .update(|c| c.mysql.root_password = "it-s3cret".into())
                .unwrap();
            configure_all(&ctx).unwrap();
            let config_inc =
                std::fs::read_to_string(paths.phpmyadmin_config_dir().join("config.inc.php"))
                    .unwrap();
            assert!(!config_inc.contains("it-s3cret"), "{config_inc}");
            let (status, body) = get(
                &format!("http://127.0.0.1:{HTTP_PORT}/index.php"),
                Some("phpmyadmin.localhost"),
            )
            .await;
            assert_eq!(status, 200, "phpMyAdmin login form: {body}");
            assert!(
                body.contains("name=\"pma_password\""),
                "login form expected once a root password is set: {}",
                &body[..body.len().min(800)]
            );
            ctx.config
                .update(|c| c.mysql.root_password = String::new())
                .unwrap();
            configure_all(&ctx).unwrap();
            let (status, body) = get(
                &format!("http://127.0.0.1:{HTTP_PORT}/index.php"),
                Some("phpmyadmin.localhost"),
            )
            .await;
            assert_eq!(status, 200, "phpMyAdmin automatic login: {body}");
            assert!(
                !body.contains("name=\"pma_password\""),
                "no login form while the root password is empty: {}",
                &body[..body.len().min(800)]
            );

            // HTTPS with StackPort's CA as the only trusted root (no keychain involved).
            let ca = reqwest::Certificate::from_pem(&std::fs::read(paths.ssl_ca_cert()).unwrap())
                .unwrap();
            let https = reqwest::Client::builder()
                .add_root_certificate(ca)
                .resolve(
                    "phpmyadmin.test",
                    std::net::SocketAddr::from(([127, 0, 0, 1], HTTPS_PORT)),
                )
                .build()
                .unwrap();
            let resp = https
                .get(format!("https://phpmyadmin.test:{HTTPS_PORT}/index.php"))
                .send()
                .await
                .expect("https through nginx with the StackPort CA");
            assert_eq!(resp.status().as_u16(), 200);
            assert!(resp.text().await.unwrap().contains("phpMyAdmin"));
            let landing = https
                .get(format!("https://localhost:{HTTPS_PORT}/"))
                .send()
                .await
                .expect("default server over https");
            assert_eq!(landing.status().as_u16(), 200);
            // Without the CA the handshake must fail: the certificate is not publicly trusted.
            let untrusting = reqwest::Client::builder()
                .resolve(
                    "phpmyadmin.test",
                    std::net::SocketAddr::from(([127, 0, 0, 1], HTTPS_PORT)),
                )
                .build()
                .unwrap();
            assert!(untrusting
                .get(format!("https://phpmyadmin.test:{HTTPS_PORT}/"))
                .send()
                .await
                .is_err());

            sup.reload("nginx").await.unwrap();
            let err = uninstall_package(&state, "nginx", &nginx, false)
                .await
                .unwrap_err();
            assert_eq!(err.kind, stackport_lib::core::errors::ErrorKind::Conflict);
        })
    };
    let outcome = scenario.await;

    // Unconditional cleanup + its own verification, whether or not the scenario above passed,
    // so a failed assertion never leaves nginx/php-fpm running under the temp root.
    sup.stop_all().await;
    assert!(sup.list().iter().all(|s| s.state == ServiceState::Stopped));
    assert!(!paths.service_pid_file("nginx").exists());
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(stackport_lib::process::ports::tcp_port_free(HTTP_PORT));
    assert!(stackport_lib::process::ports::tcp_port_free(HTTPS_PORT));

    // Re-raise the scenario's panic (job log / HTTP body and all) now that cleanup has run.
    if let Err(e) = outcome {
        std::panic::resume_unwind(e.into_panic());
    }
}
