//! A real update: PHP-FPM 8.4.27 is running, `update_package` brings 8.4.28, and the process
//! behind the socket afterwards is the new one.
//!
//! Downloads the real binaries (cached under `~/Library/Caches/stackport-it-downloads`), so it
//! only runs when `STACKPORT_IT=1` is set:
//!
//! ```text
//! STACKPORT_IT=1 cargo test --manifest-path src-tauri/Cargo.toml --test update_it \
//!     -- --ignored --nocapture
//! ```
use std::sync::Arc;
use std::time::Duration;

use stackport_lib::core::config::ConfigStore;
use stackport_lib::core::errors::ErrorKind;
use stackport_lib::core::events::RecordingSink;
use stackport_lib::core::jobs::JobStatus;
use stackport_lib::core::state::{AppState, RuntimeCtx};
use stackport_lib::installer::manifest::Manifest;
use stackport_lib::installer::remove::{remove_replaced, uninstall_package};
use stackport_lib::installer::update::update_package;
use stackport_lib::services::registry::Registry;
use stackport_lib::services::runtime::ServiceState;

mod common;
use common::{install, it_enabled, prepared_root};

const OLD: &str = "8.4.27";
const NEW: &str = "8.4.28";
const SERVICE: &str = "php-8.4";

/// The bundled list with PHP 8.4.27 — the release before the listed one — added to it.
fn manifest_with_the_older_php() -> Manifest {
    let mut manifest = Manifest::bundled().unwrap();
    let php = manifest.packages.get_mut("php").unwrap();
    let mut old = php
        .versions
        .iter()
        .find(|v| v.version == NEW)
        .expect("the bundled list names the version this test updates to")
        .clone();
    old.version = OLD.into();
    old.default = false;
    for (name, sha256) in [
        (
            "cli",
            "9f87fd88dc3df917cf7ed60ddbdd9848b3d9d11c2740024e0139a91cd318e912",
        ),
        (
            "fpm",
            "140fda2fc6a900f21ca4d303bb478975a8351e130b3a55c8b43978b1bc62ef94",
        ),
    ] {
        let asset = old.assets.get_mut(name).unwrap();
        asset.url = asset.url.replace(NEW, OLD);
        asset.sha256 = sha256.into();
        asset.size = None;
    }
    php.versions.push(old);
    manifest
}

#[ignore]
#[tokio::test(flavor = "multi_thread")]
async fn a_running_php_fpm_is_updated_in_place() {
    if !it_enabled() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let paths = prepared_root(tmp.path());
    let config = Arc::new(ConfigStore::load_or_default(&paths).unwrap());
    let state = AppState::new(
        Arc::new(RecordingSink::default()),
        Arc::new(manifest_with_the_older_php()),
        Arc::new(Registry::default_registry()),
        stackport_lib::installer::download::http_client().unwrap(),
    );
    state.set_runtime(RuntimeCtx {
        paths: paths.clone(),
        config,
    });
    let sup = state.supervisor().unwrap();

    install(&state, "php", OLD).await;
    let ini = paths.php_config_dir("8.4").join("php.ini");
    let mine = format!(
        "{}\n; my own line\n",
        std::fs::read_to_string(&ini).unwrap()
    );
    std::fs::write(&ini, &mine).unwrap();
    let settings = state.runtime().unwrap().config.clone();
    settings
        .update(|c| c.services.get_mut(SERVICE).unwrap().autostart = false)
        .unwrap();
    sup.refresh();
    let before = sup.start(SERVICE).await.unwrap();
    assert_eq!(before.version.as_deref(), Some(OLD));

    let job = update_package(&state, "php", NEW).unwrap();
    let info = state
        .jobs
        .wait(&job, Duration::from_secs(600))
        .await
        .expect("job");
    let after = sup.status(SERVICE).unwrap();
    // The version left behind goes without the service noticing; the running one stays protected.
    let refused = uninstall_package(&state, "php", NEW, false).await;
    let removed = remove_replaced(&state).await;
    let undisturbed = sup.status(SERVICE).unwrap();
    // Stopped before anything is asserted, so a failure leaves no process behind.
    let running = after.pid.and_then(stackport_lib::process::pidfile::exe_of);
    let socket = paths.php_sock("8.4").exists();
    sup.stop_all().await;

    assert_eq!(info.status, JobStatus::Succeeded, "{info:?}");
    assert_eq!(after.state, ServiceState::Running);
    assert_ne!(after.pid, before.pid);
    assert_eq!(after.version.as_deref(), Some(NEW));
    let exe = running
        .expect("the process has a path")
        .display()
        .to_string();
    assert!(exe.contains(NEW), "{exe}");
    assert!(socket, "the pool answers on the same socket");
    assert_eq!(
        std::fs::read_to_string(&ini).unwrap(),
        mine,
        "the user's php.ini survives the update"
    );
    assert!(
        !settings.get().services[SERVICE].autostart,
        "and so does turning its autostart off"
    );
    assert_eq!(refused.unwrap_err().kind, ErrorKind::Conflict);
    removed.unwrap();
    assert!(!paths.service_dir("php", OLD).exists());
    assert!(paths.service_dir("php", NEW).is_dir());
    assert_eq!(undisturbed.pid, after.pid);
    assert_eq!(undisturbed.state, ServiceState::Running);
}
