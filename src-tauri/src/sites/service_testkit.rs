//! Test-only builders for the sites pipeline (compiled under `cfg(test)` only): a StackPort
//! root with one PHP series, an optional fake `nginx` that answers the way a test needs, and a
//! Laravel project to point a site at. Shared by [`super`]'s own test modules and by
//! [`crate::sites::queries`]'s, which needs a real site on disk before it can ask anything.
use std::sync::Arc;

use crate::core::config::ConfigStore;
use crate::core::paths::Paths;
use crate::installer::steps::InstallCtx;
use crate::services::traits::mark_installed;
use crate::sites::model::{SiteForm, SiteKind};

/// A fake `nginx` that accepts whatever candidate it is given.
pub(crate) const FAKE_NGINX_OK: &str = "#!/bin/sh\necho 'syntax is ok' >&2\n";
/// …and one that rejects it the way a real duplicate `server_name` would.
pub(crate) const FAKE_NGINX_BAD: &str =
    "#!/bin/sh\necho 'nginx: [emerg] duplicate server name \"shop.test\"' >&2\nexit 1\n";

pub(crate) const NGINX_VERSION: &str = "1.30.5";

pub(crate) struct Fixture {
    _tmp: tempfile::TempDir,
    pub(crate) ctx: InstallCtx,
    pub(crate) project: std::path::PathBuf,
}

impl Fixture {
    pub(crate) fn nginx_dir(&self) -> std::path::PathBuf {
        self.ctx.paths.service_dir("nginx", NGINX_VERSION)
    }
    /// Swaps the fake `nginx` for one that answers differently — the seam a test needs when the
    /// candidate has to be accepted once and rejected afterwards.
    pub(crate) fn set_nginx(&self, body: &str) {
        let bin = self.nginx_dir().join("bin/nginx");
        std::fs::write(&bin, body).unwrap();
        crate::core::fsx::set_mode(&bin, 0o755).unwrap();
    }
}

pub(crate) fn fixture(nginx_body: Option<&str>) -> Fixture {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path().join("root"));
    paths.ensure_layout().unwrap();
    let config = Arc::new(ConfigStore::load_or_default(&paths).unwrap());
    config
        .update(|c| c.default_php = Some("8.4".into()))
        .unwrap();

    // a PHP series
    let php = paths.service_dir("php", "8.4.24");
    std::fs::create_dir_all(php.join("sbin")).unwrap();
    std::fs::write(php.join("sbin/php-fpm"), b"").unwrap();
    mark_installed(&php).unwrap();

    if let Some(body) = nginx_body {
        let dir = paths.service_dir("nginx", NGINX_VERSION);
        std::fs::create_dir_all(dir.join("bin")).unwrap();
        std::fs::create_dir_all(dir.join("conf")).unwrap();
        std::fs::write(dir.join("bin/nginx"), body).unwrap();
        crate::core::fsx::set_mode(&dir.join("bin/nginx"), 0o755).unwrap();
        std::fs::write(dir.join("conf/mime.types"), "types {}\n").unwrap();
        std::fs::write(dir.join("conf/fastcgi_params"), "fastcgi_param X y;\n").unwrap();
        mark_installed(&dir).unwrap();
    }

    let project = tmp.path().join("projects/shop");
    std::fs::create_dir_all(project.join("public")).unwrap();
    std::fs::write(project.join("artisan"), b"x").unwrap();
    std::fs::write(project.join("public/index.php"), b"<?php").unwrap();

    Fixture {
        ctx: InstallCtx {
            config,
            manifest: Arc::new(crate::installer::manifest::Manifest::bundled().unwrap()),
            http: crate::installer::download::http_client().unwrap(),
            paths,
        },
        project,
        _tmp: tmp,
    }
}

pub(crate) fn form(f: &Fixture, domain: &str) -> SiteForm {
    SiteForm {
        name: "Shop".into(),
        domain: domain.into(),
        aliases: Vec::new(),
        path: f.project.display().to_string(),
        public_path: "public".into(),
        kind: SiteKind::Laravel,
        php: Some("8.4".into()),
        ssl: true,
        force_https: true,
        max_body_size: "256m".into(),
    }
}
