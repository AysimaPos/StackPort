//! A newer online list and a state to adopt it into, for the catalog's own tests and for the
//! background check's.
use super::*;
use crate::core::config::ConfigStore;
use crate::core::events::{EventSink, RecordingSink};
use crate::core::state::RuntimeCtx;
use crate::installer::manifest::{ArchiveKind, Asset, BuildSource};

/// A valid manifest built from the bundled one with PHP replaced by a version the bundled file
/// has never heard of — every registered package stays described — and published after it.
pub(crate) fn remote_manifest() -> Manifest {
    let mut m = Manifest::bundled().unwrap();
    m.revision += 1;
    let php = m.packages.get_mut("php").unwrap();
    php.versions.truncate(1);
    let v = &mut php.versions[0];
    v.version = "9.9.9".into();
    v.series = Some("9.9".into());
    v.default = true;
    v.lts = false;
    v.assets.insert(
        "cli".to_string(),
        Asset {
            url: "https://example.com/php-9.9.9-cli.tar.gz".into(),
            sha256: "a".repeat(64),
            size: Some(1024),
            kind: ArchiveKind::TarGz,
            strip_components: 1,
        },
    );
    v.build.insert(
        "src".to_string(),
        BuildSource {
            url: "https://example.com/php-9.9.9-src.tar.gz".into(),
            sha256: "b".repeat(64),
            dir: "php-9.9.9".into(),
            strip_components: 0,
        },
    );
    m
}

pub(crate) fn state_over(root: &std::path::Path, sink: Arc<RecordingSink>) -> AppState {
    let paths = Paths::new(root);
    paths.ensure_layout().unwrap();
    let state = AppState::new(
        sink as Arc<dyn EventSink>,
        Arc::new(Manifest::bundled().unwrap()),
        Arc::new(Registry::default_registry()),
        crate::installer::download::http_client().unwrap(),
    );
    state.set_runtime(RuntimeCtx {
        config: Arc::new(ConfigStore::load_or_default(&paths).unwrap()),
        paths,
    });
    state
}
