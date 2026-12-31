use super::*;
use crate::core::config::ConfigStore;
use crate::core::events::RecordingSink;
use crate::core::paths::Paths;
use crate::core::state::RuntimeCtx;
use crate::installer::manifest::Manifest;
use crate::services::registry::Registry;
use crate::services::traits::mark_installed;
use crate::sites::model::{SiteForm, SiteKind};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// A fake `nginx` that accepts every candidate — enough for `validate_candidate`, which only
/// looks at the exit code and the `syntax is ok` line.
pub(super) const FAKE_NGINX: &str = "#!/bin/sh\necho 'syntax is ok' >&2\n";

pub(super) struct Fixture {
    pub(super) _tmp: tempfile::TempDir,
    pub(super) ctx: InstallCtx,
    pub(super) state: AppState,
    pub(super) sink: Arc<RecordingSink>,
    pub(super) projects: PathBuf,
}

impl Fixture {
    /// A project folder of the given shape, outside the StackPort root (spec §4.10).
    pub(super) fn project(&self, name: &str, kind: SiteKind) -> PathBuf {
        let dir = self.projects.join(name);
        std::fs::create_dir_all(dir.join("public")).unwrap();
        match kind {
            SiteKind::Laravel => {
                std::fs::write(dir.join("artisan"), b"x").unwrap();
                std::fs::write(dir.join("public/index.php"), b"<?php").unwrap();
            }
            SiteKind::Php => {
                std::fs::write(dir.join("public/index.php"), b"<?php").unwrap();
            }
            SiteKind::Static => {
                std::fs::write(dir.join("public/index.html"), b"<h1>ok</h1>").unwrap();
            }
        }
        dir
    }

    pub(super) fn form(&self, domain: &str, path: &Path, kind: SiteKind) -> SiteForm {
        SiteForm {
            name: domain.into(),
            domain: domain.into(),
            aliases: Vec::new(),
            path: path.display().to_string(),
            public_path: "public".into(),
            kind,
            php: kind.runs_php().then(|| "8.4".to_string()),
            ssl: true,
            force_https: true,
            max_body_size: "256m".into(),
        }
    }

    /// A Laravel project already added as `shop.test`, which most tests start from.
    pub(super) async fn with_shop(&self) -> PathBuf {
        let project = self.project("shop", SiteKind::Laravel);
        add(
            &self.state,
            self.form("shop.test", &project, SiteKind::Laravel),
        )
        .await
        .unwrap();
        project
    }

    pub(super) fn emitted(&self, name: &str) -> usize {
        self.sink
            .events
            .lock()
            .unwrap()
            .iter()
            .filter(|(event, _)| event == name)
            .count()
    }
}

/// A root with one PHP series and a fake nginx, and an `AppState` that shares them.
///
/// The state deliberately gets a `RuntimeCtx` but **no `Supervisor`**: `AppState::set_runtime`
/// would build a real one, and the add pipeline would then genuinely spawn the fake php-fpm and
/// nginx and bind-probe ports 80/443 on the developer's machine. Without a supervisor every
/// `state.supervisor()` is `Err`, which the command layer already reads as "nothing is running,
/// nothing to start or reload" — the state StackPort is in before any service has been started.
/// Starting real daemons belongs to the `#[ignore]`d integration tests (CLAUDE.md §6).
pub(super) fn fixture() -> Fixture {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path().join("root"));
    paths.ensure_layout().unwrap();
    let config = Arc::new(ConfigStore::load_or_default(&paths).unwrap());
    config
        .update(|c| c.default_php = Some("8.4".into()))
        .unwrap();

    let php = paths.service_dir("php", "8.4.24");
    std::fs::create_dir_all(php.join("sbin")).unwrap();
    std::fs::write(php.join("sbin/php-fpm"), b"").unwrap();
    mark_installed(&php).unwrap();

    let nginx = paths.service_dir("nginx", "1.30.5");
    std::fs::create_dir_all(nginx.join("bin")).unwrap();
    std::fs::create_dir_all(nginx.join("conf")).unwrap();
    std::fs::write(nginx.join("bin/nginx"), FAKE_NGINX).unwrap();
    crate::core::fsx::set_mode(&nginx.join("bin/nginx"), 0o755).unwrap();
    std::fs::write(nginx.join("conf/mime.types"), "types {}\n").unwrap();
    std::fs::write(nginx.join("conf/fastcgi_params"), "fastcgi_param X y;\n").unwrap();
    mark_installed(&nginx).unwrap();

    let sink = Arc::new(RecordingSink::default());
    let state = AppState::new(
        sink.clone(),
        Arc::new(Manifest::bundled().unwrap()),
        Arc::new(Registry::default_registry()),
        crate::installer::download::http_client().unwrap(),
    );
    if let Ok(mut slot) = state.runtime.write() {
        *slot = Some(Arc::new(RuntimeCtx {
            paths: paths.clone(),
            config: config.clone(),
        }));
    }
    let ctx = InstallCtx {
        manifest: state.manifest(),
        http: state.http.clone(),
        paths,
        config,
    };
    Fixture {
        ctx,
        state,
        sink,
        projects: tmp.path().join("projects"),
        _tmp: tmp,
    }
}

/// A site record straight from the model, so `services_for` can be exercised without a
/// supervisor, a filesystem walk or an `add`.
pub(super) fn stored_site(
    id: &str,
    kind: SiteKind,
    php: Option<&str>,
) -> crate::sites::model::Site {
    crate::sites::model::Site {
        id: id.into(),
        name: id.into(),
        domain: format!("{id}.test"),
        aliases: Vec::new(),
        path: format!("/projects/{id}").into(),
        public_path: "public".into(),
        kind,
        php: php.map(str::to_string),
        ssl: true,
        force_https: true,
        max_body_size: "256m".into(),
        created_at: "2026-09-17T10:00:00+03:00".into(),
    }
}
