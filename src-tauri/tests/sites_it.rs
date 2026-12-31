//! Real nginx + php-fpm serving two real sites: the add pipeline end to end, HTTPS with
//! certificates trusted only through StackPort's own CA, force-HTTPS, an alias, the doctor and a
//! removal that takes the generated files but never the project folder (Plan 05, Task 13).
//!
//! Shares the download cache with the other real-binary suites
//! (`~/Library/Caches/stackport-it-downloads`) and uses ports of its own — 18082/18445, against
//! `runtime_it`'s 18080/18443, `config_editing_it`'s 18081/18444 and `mysql_it`'s 13307 — so all
//! four can run in the same `cargo test` invocation. Downloads real PHP / nginx-source archives
//! the first time (cached afterwards) and builds nginx from source (a couple of minutes on an
//! M1), so it only runs when `STACKPORT_IT=1` is set:
//!
//! ```text
//! STACKPORT_IT=1 cargo test --manifest-path src-tauri/Cargo.toml --test sites_it \
//!     -- --ignored --nocapture
//! ```
//!
//! Without `STACKPORT_IT=1` the test body returns immediately after printing a note; the
//! `#[ignore]` attribute also keeps a plain `cargo test` from running it at all (it is reported
//! as ignored).
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use stackport_lib::core::config::ConfigStore;
use stackport_lib::core::events::RecordingSink;
use stackport_lib::core::paths::{php_series, Paths};
use stackport_lib::core::state::{AppState, RuntimeCtx};
use stackport_lib::installer::manifest::Manifest;
use stackport_lib::services::configure::installed_php_series;
use stackport_lib::services::registry::Registry;
use stackport_lib::services::runtime::ServiceState;
use stackport_lib::sites::doctor::{self, Check, DoctorCtx};
use stackport_lib::sites::fixes::LARAVEL_CREATE;
use stackport_lib::sites::model::{SiteForm, SiteKind};
use stackport_lib::sites::{service, store};

mod common;
use common::{install, it_enabled, write};

const HTTP_PORT: u16 = 18082;
const HTTPS_PORT: u16 = 18445;

/// The static site's folder name carries a space on purpose: `nginx::sites::render_site` emits
/// `root` as a quoted token, and only a real `nginx -t` plus a real request proves that a folder
/// name nginx would otherwise split into two arguments survives the whole way.
const DOCS_FOLDER: &str = "docs site";

// --- setup helpers, copied from `tests/runtime_it.rs` ---------------------------------------

/// Just enough of a Laravel checkout for `sites::detect` and the doctor: an `artisan`, a
/// `composer.json`, an `.env.example` with **no** `.env` next to it (that is the doctor finding
/// assertion 6 asks for) and a front controller that says who answered.
fn make_laravel(dir: &Path) {
    write(&dir.join("artisan"), "#!/usr/bin/env php\n<?php\n");
    write(
        &dir.join("composer.json"),
        "{\"require\":{\"php\":\"^8.2\"}}",
    );
    write(&dir.join(".env.example"), "APP_KEY=\n");
    write(
        &dir.join("public/index.php"),
        "<?php echo \"SHOP OK \" . PHP_VERSION;",
    );
    for sub in LARAVEL_CREATE {
        std::fs::create_dir_all(dir.join(sub)).unwrap();
    }
}

fn make_static(dir: &Path) {
    write(&dir.join("index.html"), "<h1>DOCS OK</h1>\n");
}

fn https_addr() -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], HTTPS_PORT))
}

/// A client whose **only** trusted root is StackPort's own CA — the keychain is never involved,
/// so every 200 below is proof that the site certificate chains up to `ssl/ca/stackport-ca.pem`.
fn https_client(paths: &Paths) -> reqwest::Client {
    let ca = reqwest::Certificate::from_pem(&std::fs::read(paths.ssl_ca_cert()).unwrap()).unwrap();
    reqwest::Client::builder()
        .add_root_certificate(ca)
        .resolve("shop.test", https_addr())
        .resolve("www.shop.test", https_addr())
        .resolve("docs.test", https_addr())
        .build()
        .unwrap()
}

async fn get(client: &reqwest::Client, url: &str) -> (u16, String) {
    let resp = client
        .get(url)
        .send()
        .await
        .unwrap_or_else(|e| panic!("{url}: {e}"));
    let status = resp.status().as_u16();
    (status, resp.text().await.unwrap_or_default())
}

/// nginx's SIGHUP reload is asynchronous, so a request made the instant `Supervisor::reload`
/// returns is still answered by the old configuration: the signal has only been *delivered*, and
/// the master then re-reads its files, forks new workers and lets the old ones drain. Measured
/// while writing this test: the request right after the call saw the removed site's 301, the one
/// 250 ms later saw the default server. So a post-reload check polls for the expected status
/// instead of racing nginx — bounded, so a configuration that never arrives still fails loudly
/// with the last status and body it saw rather than hanging.
async fn get_after_reload(client: &reqwest::Client, url: &str, want: u16) -> (u16, String) {
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        let (status, body) = get(client, url).await;
        if status == want || std::time::Instant::now() >= deadline {
            return (status, body);
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

fn form(domain: &str, path: &Path, kind: SiteKind, php: Option<&str>) -> SiteForm {
    SiteForm {
        name: String::new(),
        domain: domain.to_string(),
        aliases: Vec::new(),
        path: path.display().to_string(),
        public_path: String::new(),
        kind,
        php: php.map(str::to_string),
        ssl: true,
        force_https: false,
        max_body_size: "256m".into(),
    }
}

#[ignore]
#[tokio::test(flavor = "multi_thread")]
async fn sites_are_served_over_https_and_removed_cleanly() {
    if !it_enabled() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path().join("root"));
    paths.ensure_layout().unwrap();
    // Reuse downloads across runs (and with the other suites): a persistent folder outside the
    // tempdir. Nothing here ever touches /Applications/StackPort, /etc, the keychain or Firefox.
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
    let series = php_series(&php);

    // The scenario runs on a spawned task so a panicking assertion is delivered as an
    // `Err(JoinError)` instead of unwinding straight through this function: that lets the
    // `stop_all` / port-free cleanup below run unconditionally, on both the happy path and a
    // failure, exactly like `runtime_it.rs`.
    let scenario = {
        let state = state.clone();
        let paths = paths.clone();
        let sup = sup.clone();
        let ctx = ctx.clone();
        let series = series.clone();
        tokio::spawn(async move {
            install(&state, "cacert", &cacert).await;
            install(&state, "php", &php).await;
            install(&state, "nginx", &nginx).await;

            // Both projects live under the temp root's own `www/` — `sites::pathrules` only
            // accepts a folder inside the StackPort root when it is there.
            let shop_dir = paths.www().join("shop");
            let docs_dir = paths.www().join(DOCS_FOLDER);
            make_laravel(&shop_dir);
            make_static(&docs_dir);

            // The real pipeline: validate → certificate → `nginx -t` on the candidate set →
            // `sites.json` → `configure_all`. No shortcut, no hand-written vhost.
            let shop = service::add_blocking(
                &ctx,
                &SiteForm {
                    name: "Shop".into(),
                    aliases: vec!["www.shop.test".into()],
                    public_path: "public".into(),
                    force_https: true,
                    ..form("shop.test", &shop_dir, SiteKind::Laravel, Some(&series))
                },
            )
            .unwrap();
            assert_eq!(shop.id, "shop");
            // Canonical against canonical: a temp dir under /var/folders canonicalises to
            // /private/var/..., so the raw path is never the right thing to compare against.
            assert_eq!(shop.path, std::fs::canonicalize(&shop_dir).unwrap());

            let docs =
                service::add_blocking(&ctx, &form("docs.test", &docs_dir, SiteKind::Static, None))
                    .unwrap();
            assert_eq!(docs.id, "docs");
            assert_eq!(docs.php, None);
            let vhost =
                std::fs::read_to_string(paths.nginx_site_conf(&docs.id)).unwrap_or_default();
            assert!(
                vhost.contains(&format!("root \"{}\"", docs.path.display())),
                "a folder name with a space has to be rendered as a quoted token: {vhost}"
            );

            for (id, r) in sup.start_all(false).await {
                r.unwrap_or_else(|e| panic!("{id}: {e:?}"));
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

            let https = https_client(&paths);

            // --- 1. The Laravel site answers over HTTPS, trusted through StackPort's CA alone.
            let (status, body) = get(&https, &format!("https://shop.test:{HTTPS_PORT}/")).await;
            assert_eq!(status, 200, "shop over https: {body}");
            assert!(body.contains("SHOP OK"), "php-fpm answered with: {body}");

            // --- 2. The alias answers too (the `*.domain` + alias SAN list and `server_name`).
            let (status, body) = get(&https, &format!("https://www.shop.test:{HTTPS_PORT}/")).await;
            assert_eq!(status, 200, "alias over https: {body}");
            assert!(body.contains("SHOP OK"), "alias answered with: {body}");

            // --- 3. Force-HTTPS: port 80 redirects, and nginx's `$host` drops the port, so the
            // Location the spec's template produces is scheme-only.
            let plain = reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .resolve("shop.test", SocketAddr::from(([127, 0, 0, 1], HTTP_PORT)))
                .build()
                .unwrap();
            let resp = plain
                .get(format!("http://shop.test:{HTTP_PORT}/"))
                .send()
                .await
                .expect("force-https redirect over plain http");
            assert_eq!(resp.status().as_u16(), 301);
            assert_eq!(
                resp.headers()
                    .get("location")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or_default(),
                "https://shop.test/"
            );

            // --- 4. A static site serves without any PHP location at all.
            let (status, body) = get(&https, &format!("https://docs.test:{HTTPS_PORT}/")).await;
            assert_eq!(status, 200, "docs over https: {body}");
            assert!(
                body.contains("DOCS OK"),
                "static site answered with: {body}"
            );

            // --- 5. Without the CA the very same request fails: the certificate is local-only.
            let untrusting = reqwest::Client::builder()
                .resolve("shop.test", https_addr())
                .build()
                .unwrap();
            assert!(untrusting
                .get(format!("https://shop.test:{HTTPS_PORT}/"))
                .send()
                .await
                .is_err());

            // --- 6. The doctor: a fixable `.env` finding (there is an `.env.example`), and
            // nothing wrong with the folder or the document root.
            let cert_days_left =
                stackport_lib::ssl::ca::read_cert_info(&paths.ssl_site_leaf(&shop.domain))
                    .map(|info| info.days_left)
                    .ok();
            assert!(
                cert_days_left.is_some_and(|days| days > 30),
                "the site certificate should be freshly issued: {cert_days_left:?}"
            );
            let dctx = DoctorCtx {
                site_url: format!("https://shop.test:{HTTPS_PORT}"),
                mysql: None,
                php_installed: installed_php_series(&paths),
                fallback_php: Some(series.clone()),
                composer_installed: false,
                cert_days_left,
            };
            let findings = doctor::run(&shop, &dctx);
            let env = findings
                .iter()
                .find(|f| f.check == Check::Env)
                .unwrap_or_else(|| panic!("no .env finding in {findings:#?}"));
            assert!(
                env.fixable,
                ".env.example is there, so the copy fix has to be offered: {env:?}"
            );
            assert!(
                !findings
                    .iter()
                    .any(|f| matches!(f.check, Check::Folder | Check::DocumentRoot)),
                "the folder and public/ are both there: {findings:#?}"
            );

            // --- 7. Removal takes the generated files and the certificate, never the project.
            let removed = service::remove_blocking(&ctx, "shop").unwrap();
            assert_eq!(removed.domain, "shop.test");
            sup.reload("nginx").await.unwrap();
            assert!(!paths.nginx_site_conf("shop").exists());
            assert!(!paths.nginx_site_custom_dir("shop").exists());
            assert!(!paths.ssl_site_dir("shop.test").exists());
            assert!(
                shop_dir.join("public/index.php").is_file(),
                "the project folder is never touched by a removal"
            );
            let left = store::load(&paths).unwrap();
            assert_eq!(
                left.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
                vec!["docs"]
            );
            let (status, body) =
                get_after_reload(&plain, &format!("http://shop.test:{HTTP_PORT}/"), 200).await;
            assert_eq!(status, 200, "default server after the removal: {body}");
            assert!(body.contains("StackPort"), "landing page: {body}");
        })
    };
    let outcome = scenario.await;

    // --- 8. Unconditional cleanup + its own verification, whether or not the scenario above
    // passed, so a failed assertion never leaves nginx/php-fpm running under the temp root.
    sup.stop_all().await;
    assert!(sup.list().iter().all(|s| s.state == ServiceState::Stopped));
    assert!(!paths.service_pid_file("nginx").exists());
    assert!(!paths.service_pid_file(&format!("php-{series}")).exists());
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(stackport_lib::process::ports::tcp_port_free(HTTP_PORT));
    assert!(stackport_lib::process::ports::tcp_port_free(HTTPS_PORT));

    // Re-raise the scenario's panic (job log / HTTP body and all) now that cleanup has run.
    if let Err(e) = outcome {
        std::panic::resume_unwind(e.into_panic());
    }
}
