use super::*;
use crate::core::config::ConfigStore;
use crate::installer::manifest::{ArchiveKind, Manifest};
use crate::services::traits::mark_installed;
use crate::shell::shims::NODE_TOOLS;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const VERSION: &str = "24.24.0";

fn ctx(root: &Path) -> InstallCtx {
    let paths = Paths::new(root);
    paths.ensure_layout().unwrap();
    InstallCtx {
        config: Arc::new(ConfigStore::load_or_default(&paths).unwrap()),
        manifest: Arc::new(Manifest::bundled().unwrap()),
        http: crate::installer::download::http_client().unwrap(),
        paths,
    }
}

/// A believable extracted Node tree: the binary plus the three CLI scripts the shims call.
fn fake_install(paths: &Paths) -> PathBuf {
    let dir = paths.node_dir(VERSION);
    std::fs::create_dir_all(dir.join("bin")).unwrap();
    std::fs::write(dir.join(NODE_BIN), b"#!/bin/sh\n").unwrap();
    for (_, script) in NODE_TOOLS {
        let path = dir.join(script);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"// cli").unwrap();
    }
    dir
}

#[test]
fn the_bundled_manifest_pins_the_verified_tarball() {
    let manifest = Manifest::bundled().unwrap();
    let version = manifest.default_version(NODE_ID).unwrap();
    assert_eq!(version.version, VERSION);
    assert!(version.lts);
    let tar = version.assets.get("tar").unwrap();
    assert_eq!(
        tar.url,
        "https://nodejs.org/dist/v24.24.0/node-v24.24.0-darwin-arm64.tar.gz"
    );
    assert_eq!(
        tar.sha256,
        "a729e07b7a04780eaf657544ab0a6d6c25a64a06f835cbc4caf50d9fe4126e14"
    );
    assert_eq!(tar.size, Some(53_188_409));
    assert_eq!(tar.kind, ArchiveKind::TarGz);
    assert_eq!(tar.strip_components, 1, "the archive has one top-level dir");
}

#[test]
fn install_steps_download_to_the_cache_and_extract_into_the_version_directory() {
    let tmp = tempfile::tempdir().unwrap();
    let c = ctx(tmp.path());
    let version = c.manifest.default_version(NODE_ID).unwrap().clone();
    let steps = NodePackage.install_steps(&version, &c.paths).unwrap();

    assert_eq!(steps.len(), 4, "{steps:?}");
    match &steps[1] {
        InstallStep::Download {
            url, sha256, dest, ..
        } => {
            assert!(url.ends_with("node-v24.24.0-darwin-arm64.tar.gz"));
            assert_eq!(sha256.len(), 64);
            assert_eq!(
                dest,
                &c.paths
                    .cache_downloads()
                    .join("node-v24.24.0-darwin-arm64.tar.gz")
            );
        }
        other => panic!("{other:?}"),
    }
    match &steps[2] {
        InstallStep::ExtractTarGz {
            dest,
            strip_components,
            ..
        } => {
            assert_eq!(dest, &c.paths.node_dir(VERSION));
            assert_eq!(*strip_components, 1);
        }
        other => panic!("{other:?}"),
    }
    assert!(matches!(steps[3], InstallStep::StripQuarantine { .. }));
}

#[test]
fn installed_node_needs_the_binary_and_the_marker() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    assert!(installed_node(&paths).is_none());

    let dir = fake_install(&paths);
    assert!(
        installed_node(&paths).is_none(),
        "an unmarked directory is a failed install, not an installation"
    );
    mark_installed(&dir).unwrap();

    let found = installed_node(&paths).unwrap();
    assert_eq!(found.version, VERSION);
    assert_eq!(found.id, NODE_ID);
    assert_eq!(found.path, dir);
}

#[test]
fn post_install_writes_four_shims_that_call_node_directly() {
    let tmp = tempfile::tempdir().unwrap();
    let c = ctx(tmp.path());
    let dir = fake_install(&c.paths);
    let installed = InstalledVersion {
        id: NODE_ID.into(),
        version: VERSION.into(),
        series: None,
        path: dir.clone(),
    };

    NodePackage.post_install(&installed, &c).unwrap();

    let node_shim = std::fs::read_to_string(c.paths.bin().join("node")).unwrap();
    assert!(node_shim.starts_with("#!/bin/sh"));
    assert!(node_shim.contains(&format!(
        "exec \"{}\" \"$@\"",
        dir.join("bin/node").display()
    )));
    assert_eq!(
        std::fs::metadata(c.paths.bin().join("node"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o755
    );

    let npm = std::fs::read_to_string(c.paths.bin().join("npm")).unwrap();
    assert!(
        npm.contains(&format!(
            "exec \"{}\" \"{}\" \"$@\"",
            dir.join("bin/node").display(),
            dir.join("lib/node_modules/npm/bin/npm-cli.js").display()
        )),
        "{npm}"
    );
    assert!(
        !npm.contains("env node"),
        "the shim must not depend on node already being on PATH"
    );
    for tool in ["npx", "corepack"] {
        let body = std::fs::read_to_string(c.paths.bin().join(tool)).unwrap();
        assert!(
            body.contains(&dir.join("bin/node").display().to_string()),
            "{tool}"
        );
        assert_eq!(
            std::fs::metadata(c.paths.bin().join(tool))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o755
        );
    }
}

#[test]
fn post_install_refuses_an_archive_without_the_node_binary() {
    let tmp = tempfile::tempdir().unwrap();
    let c = ctx(tmp.path());
    let dir = c.paths.node_dir(VERSION);
    std::fs::create_dir_all(&dir).unwrap();
    let installed = InstalledVersion {
        id: NODE_ID.into(),
        version: VERSION.into(),
        series: None,
        path: dir,
    };

    let err = NodePackage.post_install(&installed, &c).unwrap_err();

    assert_eq!(err.kind, crate::core::errors::ErrorKind::NotInstalled);
    assert!(err.message.contains("Node"), "{}", err.message);
    assert!(
        !c.paths.bin().join("node").exists(),
        "no shim for a broken install"
    );
}

#[test]
fn uninstall_removes_the_shims_and_the_version_directory() {
    let tmp = tempfile::tempdir().unwrap();
    let c = ctx(tmp.path());
    let dir = fake_install(&c.paths);
    mark_installed(&dir).unwrap();
    let installed = InstalledVersion {
        id: NODE_ID.into(),
        version: VERSION.into(),
        series: None,
        path: dir.clone(),
    };
    NodePackage.post_install(&installed, &c).unwrap();

    NodePackage.uninstall(&installed, &c, false).unwrap();

    assert!(!dir.exists());
    for tool in ["node", "npm", "npx", "corepack"] {
        assert!(!c.paths.bin().join(tool).exists(), "{tool}");
    }
    assert!(installed_node(&c.paths).is_none());
}

/// A manifest bump leaves two version directories until the old one is uninstalled (the
/// installer never deletes an older tree). Removing the old one must not take `node`/`npm`
/// off the PATH while a working Node is still installed — same rule as Composer's shim.
#[test]
fn uninstall_repoints_the_shims_at_a_remaining_version() {
    let tmp = tempfile::tempdir().unwrap();
    let c = ctx(tmp.path());
    let old_dir = fake_install(&c.paths);
    mark_installed(&old_dir).unwrap();
    let old = InstalledVersion {
        id: NODE_ID.into(),
        version: VERSION.into(),
        series: None,
        path: old_dir.clone(),
    };
    NodePackage.post_install(&old, &c).unwrap();

    const NEWER: &str = "24.99.0";
    let new_dir = c.paths.node_dir(NEWER);
    std::fs::create_dir_all(new_dir.join("bin")).unwrap();
    std::fs::write(new_dir.join(NODE_BIN), b"#!/bin/sh\n").unwrap();
    for (_, script) in NODE_TOOLS {
        let path = new_dir.join(script);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"// cli").unwrap();
    }
    mark_installed(&new_dir).unwrap();

    NodePackage.uninstall(&old, &c, false).unwrap();

    assert!(!old_dir.exists());
    assert!(new_dir.exists(), "the surviving version is left alone");
    for tool in ["node", "npm", "npx", "corepack"] {
        let shim = std::fs::read_to_string(c.paths.bin().join(tool))
            .unwrap_or_else(|e| panic!("{tool} shim is gone: {e}"));
        assert!(shim.contains(NEWER), "{tool} must point at {NEWER}: {shim}");
        assert!(!shim.contains(VERSION), "{tool} still points at {VERSION}");
    }
    assert_eq!(
        installed_node(&c.paths).map(|v| v.version),
        Some(NEWER.to_string())
    );
}

#[test]
fn the_registry_offers_node_last() {
    let ids: Vec<&str> = crate::services::registry::Registry::default_registry()
        .all()
        .iter()
        .map(|p| p.id())
        .collect();
    assert_eq!(
        ids.first(),
        Some(&"cacert"),
        "the CA bundle still installs first"
    );
    assert_eq!(ids.last(), Some(&NODE_ID));
}

/// `npm install -g` puts its packages into the version's own folder.
#[test]
fn globally_installed_npm_packages_are_the_users_files() {
    let tmp = tempfile::tempdir().unwrap();
    let modules = tmp.path().join("lib/node_modules");
    for shipped in ["npm", "corepack"] {
        std::fs::create_dir_all(modules.join(shipped)).unwrap();
    }
    std::fs::write(modules.join(".package-lock.json"), b"{}").unwrap();
    let node = InstalledVersion {
        id: NODE_ID.into(),
        version: "24.24.0".into(),
        series: None,
        path: tmp.path().into(),
    };
    assert!(!NodePackage.holds_user_files(&node));
    std::fs::create_dir(modules.join("vite")).unwrap();
    assert!(NodePackage.holds_user_files(&node));
}
