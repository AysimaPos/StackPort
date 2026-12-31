//! A new Node.js series, for real: 24 is in use, the list brings 26, installing it moves the
//! `node` command over, and removing it brings the old one back.
//!
//! Downloads the real archives (cached under `~/Library/Caches/stackport-it-downloads`), so it
//! only runs when `STACKPORT_IT=1` is set:
//!
//! ```text
//! STACKPORT_IT=1 cargo test --manifest-path src-tauri/Cargo.toml --test new_series_it \
//!     -- --ignored --nocapture
//! ```
use std::sync::Arc;

use stackport_lib::core::config::ConfigStore;
use stackport_lib::core::errors::ErrorKind;
use stackport_lib::core::events::RecordingSink;
use stackport_lib::core::paths::Paths;
use stackport_lib::core::state::{AppState, RuntimeCtx};
use stackport_lib::installer::catalog::ActiveCatalog;
use stackport_lib::installer::install::install_package;
use stackport_lib::installer::manifest::Manifest;
use stackport_lib::installer::news::{ensure_baseline, news_since};
use stackport_lib::installer::remove::uninstall_package;
use stackport_lib::services::registry::Registry;
use stackport_lib::services::series::listed_series;

mod common;
use common::{install, it_enabled, prepared_root};

const OLD: &str = "24.24.0";
const NEW: &str = "26.15.1";

/// The bundled list with Node.js 26 added the way the catalog robot adds it.
fn manifest_with_node_26() -> Manifest {
    let mut manifest = Manifest::bundled().unwrap();
    let node = manifest.packages.get_mut("node").unwrap();
    let mut new = node.versions[0].clone();
    assert_eq!(new.version, OLD);
    new.version = NEW.into();
    new.default = false;
    let tar = new.assets.get_mut("tar").unwrap();
    tar.url = tar.url.replace(OLD, NEW);
    tar.sha256 = "61736b6519adcc3142aba5a7cffe0763cd750f96b58a27ea4c95f109d9fe6515".into();
    tar.size = None;
    node.versions.insert(0, new);
    manifest
}

/// What a terminal gets from `bin/<tool> --version`.
fn version_of(paths: &Paths, tool: &str) -> String {
    let output = std::process::Command::new(paths.bin().join(tool))
        .arg("--version")
        .output()
        .unwrap();
    assert!(output.status.success(), "{tool}: {output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

#[ignore]
#[tokio::test(flavor = "multi_thread")]
async fn a_new_node_series_is_announced_installed_and_taken_back() {
    if !it_enabled() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let paths = prepared_root(tmp.path());
    let state = AppState::new(
        Arc::new(RecordingSink::default()),
        Arc::new(Manifest::bundled().unwrap()),
        Arc::new(Registry::default_registry()),
        stackport_lib::installer::download::http_client().unwrap(),
    );
    state.set_runtime(RuntimeCtx {
        paths: paths.clone(),
        config: Arc::new(ConfigStore::load_or_default(&paths).unwrap()),
    });
    install(&state, "node", OLD).await;
    ensure_baseline(&state).unwrap();
    let known = listed_series(&state.registry, &state.manifest());
    assert!(news_since(&state, &known).is_empty());

    state.set_catalog(ActiveCatalog::bundled(Arc::new(manifest_with_node_26())));
    assert_eq!(news_since(&state, &known), ["Node.js 26"]);
    assert_eq!(version_of(&paths, "node"), format!("v{OLD}"));

    install(&state, "node", NEW).await;
    assert_eq!(version_of(&paths, "node"), format!("v{NEW}"));
    version_of(&paths, "npm");
    assert!(news_since(&state, &known).is_empty(), "it is here now");
    let catalog = state.registry.catalog(&state.manifest(), &paths, None);
    let node = catalog.iter().find(|e| e.id == "node").unwrap();
    let old = node.versions.iter().find(|v| v.version == OLD).unwrap();
    assert_eq!(old.replaced_by.as_deref(), Some(NEW));
    assert!(old.bytes.unwrap() > 50_000_000, "{:?}", old.bytes);

    uninstall_package(&state, "node", NEW, false).await.unwrap();
    assert_eq!(version_of(&paths, "node"), format!("v{OLD}"));
    version_of(&paths, "npm");
    assert!(news_since(&state, &known).is_empty(), "seen is seen");

    // With the new one back, the old one would not be used, so it is not installed next to it.
    install(&state, "node", NEW).await;
    uninstall_package(&state, "node", OLD, false).await.unwrap();
    let refused = install_package(&state, "node", OLD).unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Conflict);
    assert_eq!(version_of(&paths, "node"), format!("v{NEW}"));
}
