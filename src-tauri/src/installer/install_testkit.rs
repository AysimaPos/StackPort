use super::*;
use crate::core::config::ConfigStore;
use crate::core::events::RecordingSink;
use crate::core::paths::Paths;
use crate::core::state::RuntimeCtx;
use crate::installer::manifest::{Manifest, PackageKind, VersionManifest};
use crate::installer::steps::{InstallCtx, InstallStep};
use crate::services::registry::Registry;
use crate::services::traits::{
    installed_versions_with_marker, ManifestNeeds, Package, INSTALLED_MARKER,
};
use std::path::PathBuf;
use std::sync::Arc;

pub(in crate::installer) const FAKE_ID: &str = "fake";

pub(in crate::installer) const FAKE_VERSION: &str = "1.2.3";

/// A second version of the same fake package: two versions is what the per-package
/// install claim exists for.
pub(in crate::installer) const OTHER_VERSION: &str = "1.3.0";

pub(in crate::installer) const PAYLOAD: &str = "payload.bin";

/// A file in a version's folder that the fake package takes for the user's own.
pub(in crate::installer) const USER_FILE: &str = "mine.txt";

/// Minimal package: copies one file into the version directory, then either succeeds or
/// fails in `post_install` — the two outcomes the completion marker has to tell apart.
pub(in crate::installer) struct FakePackage {
    pub(in crate::installer) source: PathBuf,
    pub(in crate::installer) post_install_fails: bool,
}

impl Package for FakePackage {
    fn id(&self) -> &'static str {
        FAKE_ID
    }
    fn display_name(&self) -> crate::core::text::Text {
        "Sahte paket".into()
    }
    fn kind(&self) -> PackageKind {
        PackageKind::Tool
    }
    fn manifest_needs(&self) -> ManifestNeeds {
        ManifestNeeds::default()
    }
    fn installed(&self, paths: &Paths) -> Vec<InstalledVersion> {
        installed_versions_with_marker(&paths.service_root(FAKE_ID), &[PAYLOAD, INSTALLED_MARKER])
            .into_iter()
            .map(|(version, path)| InstalledVersion {
                id: FAKE_ID.into(),
                version,
                series: None,
                path,
            })
            .collect()
    }
    fn holds_user_files(&self, installed: &InstalledVersion) -> bool {
        installed.path.join(USER_FILE).exists()
    }
    fn install_steps(
        &self,
        version: &VersionManifest,
        paths: &Paths,
    ) -> AppResult<Vec<InstallStep>> {
        let dir = paths.service_dir(FAKE_ID, &version.version);
        Ok(vec![
            InstallStep::CreateDirs {
                dirs: vec![dir.clone()],
            },
            InstallStep::CopyFile {
                src: self.source.clone(),
                dest: dir.join(PAYLOAD),
                mode: 0o644,
            },
        ])
    }
    fn post_install(&self, _installed: &InstalledVersion, _ctx: &InstallCtx) -> AppResult<()> {
        match self.post_install_fails {
            true => Err(AppError::internal("Yapılandırma başarısız")),
            false => Ok(()),
        }
    }
    fn uninstall(
        &self,
        installed: &InstalledVersion,
        _ctx: &InstallCtx,
        _purge_data: bool,
    ) -> AppResult<()> {
        fsx::remove_dir_if_exists(&installed.path)
    }
}

pub(in crate::installer) fn state_with(
    paths: &Paths,
    source: PathBuf,
    post_install_fails: bool,
) -> AppState {
    let manifest: Manifest = serde_json::from_str(&format!(
        r#"{{"version":1,"packages":{{"{FAKE_ID}":{{"name":"Sahte paket","kind":"tool",
            "versions":[{{"version":"{FAKE_VERSION}"}},{{"version":"{OTHER_VERSION}"}}]}}}}}}"#
    ))
    .unwrap();
    let registry = Registry::new(vec![Arc::new(FakePackage {
        source,
        post_install_fails,
    })]);
    let state = AppState::new(
        Arc::new(RecordingSink::default()),
        Arc::new(manifest),
        Arc::new(registry),
        crate::installer::download::http_client().unwrap(),
    );
    state.set_runtime(RuntimeCtx {
        paths: paths.clone(),
        config: Arc::new(ConfigStore::load_or_default(paths).unwrap()),
    });
    state
}

pub(in crate::installer) fn fixture() -> (tempfile::TempDir, Paths, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path().join("root"));
    paths.ensure_layout().unwrap();
    let source = tmp.path().join("source.bin");
    std::fs::write(&source, b"payload").unwrap();
    (tmp, paths, source)
}

/// A temp root with an installed-looking PHP 8.4.24 (no process) and a real `AppState`
/// over the default registry — enough for `uninstall_package`'s guards.
pub(in crate::installer) fn state_with_fake_php() -> (tempfile::TempDir, AppState, Paths) {
    let (tmp, paths, _source) = fixture();
    let dir = paths.service_dir("php", "8.4.24");
    std::fs::create_dir_all(dir.join("sbin")).unwrap();
    std::fs::write(dir.join("sbin/php-fpm"), b"").unwrap();
    crate::services::traits::mark_installed(&dir).unwrap();
    let state = AppState::new(
        Arc::new(RecordingSink::default()),
        Arc::new(Manifest::bundled().unwrap()),
        Arc::new(Registry::default_registry()),
        crate::installer::download::http_client().unwrap(),
    );
    state.set_runtime(RuntimeCtx {
        paths: paths.clone(),
        config: Arc::new(ConfigStore::load_or_default(&paths).unwrap()),
    });
    (tmp, state, paths)
}
