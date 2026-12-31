use super::*;
use crate::core::config::{AppConfig, ConfigStore};
use crate::core::events::RecordingSink;
use crate::core::paths::Paths;
use crate::core::state::RuntimeCtx;
use crate::installer::manifest::Manifest;
use crate::services::registry::Registry;
use crate::services::traits::mark_installed;
use std::sync::Arc;

/// Whatever `app.package_info().version` would have said — a `…_blocking` body must not hold an
/// `AppHandle`, so every test hands it in.
pub(super) const APP_VERSION: &str = "0.1.0-test";

/// A temp HOME and a temp `/etc/resolver`. No test in this plan may read or write the real ones
/// (Global Constraints), so both are always scratch directories.
pub(super) fn scratch() -> (tempfile::TempDir, tempfile::TempDir) {
    (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap())
}

/// `settings_update`'s blocking body, dropping the "needs a re-render" flag that the
/// merge → validate → assign sequence's own tests do not care about.
pub(super) fn apply_patch(config: &ConfigStore, patch: Value) -> AppResult<AppConfig> {
    update_blocking(config, &patch).map(|(saved, _)| saved)
}

/// A site in `sites.json`, with a project folder that does not have to exist — nothing the
/// TLD guard does looks at it.
pub(super) fn site(id: &str, domain: &str, aliases: &[&str]) -> crate::sites::model::Site {
    crate::sites::model::Site {
        id: id.into(),
        name: id.into(),
        domain: domain.into(),
        aliases: aliases.iter().map(|a| (*a).to_string()).collect(),
        path: std::path::PathBuf::from("/projects").join(id),
        public_path: "public".into(),
        kind: crate::sites::model::SiteKind::Laravel,
        php: Some("8.4".into()),
        ssl: true,
        force_https: true,
        max_body_size: "256m".into(),
        created_at: "2026-09-17T10:00:00+03:00".into(),
    }
}

/// A root with just enough installed for `configure_all` to render site vhosts: nginx (whose
/// `installed_nginx` gates that whole branch) and one PHP series for the sites to name.
pub(super) fn root_with_nginx() -> (tempfile::TempDir, Paths) {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let php = paths.service_dir("php", "8.4.28");
    std::fs::create_dir_all(php.join("sbin")).unwrap();
    std::fs::write(php.join("sbin/php-fpm"), b"").unwrap();
    mark_installed(&php).unwrap();
    let nginx = paths.service_dir("nginx", "1.30.5");
    std::fs::create_dir_all(nginx.join("bin")).unwrap();
    std::fs::create_dir_all(nginx.join("conf")).unwrap();
    std::fs::write(nginx.join("bin/nginx"), b"").unwrap();
    std::fs::write(nginx.join("conf/mime.types"), "types {}\n").unwrap();
    std::fs::write(nginx.join("conf/fastcgi_params"), "fastcgi_param X y;\n").unwrap();
    mark_installed(&nginx).unwrap();
    (tmp, paths)
}

/// An `AppState` over `paths` with a sink the test can read back. Nothing is running, so the
/// reload step inside `settings::apply`'s nginx branch is a no-op.
pub(super) fn state_for(paths: &Paths) -> (AppState, Arc<RecordingSink>) {
    let sink = Arc::new(RecordingSink::default());
    let state = AppState::new(
        sink.clone(),
        Arc::new(Manifest::bundled().unwrap()),
        Arc::new(Registry::default_registry()),
        crate::installer::download::http_client().unwrap(),
    );
    state.set_runtime(RuntimeCtx {
        paths: paths.clone(),
        config: Arc::new(ConfigStore::load_or_default(paths).unwrap()),
    });
    (state, sink)
}

pub(super) fn events(sink: &RecordingSink) -> Vec<String> {
    sink.events
        .lock()
        .unwrap()
        .iter()
        .map(|(name, _)| name.clone())
        .collect()
}
