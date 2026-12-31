use super::*;
use crate::core::config::ConfigStore;
use crate::core::events::RecordingSink;
use crate::core::fsx;
use crate::core::state::RuntimeCtx;
use crate::installer::install::testkit::{
    fixture, state_with, state_with_fake_php, FAKE_ID, FAKE_VERSION, PAYLOAD,
};
use crate::installer::manifest::Manifest;
use crate::services::registry::Registry;
use std::sync::Arc;
use std::time::Duration;

#[tokio::test(flavor = "multi_thread")]
// The fake php-fpm below stands in for a daemon left behind by a previous StackPort
// session. In production it would be re-parented to launchd, which reaps it once it
// exits; here the test binary is still its biological parent, so this process is
// reaped explicitly on a background thread — otherwise, once signalled, it would sit
// as a zombie and `kill(pid, 0)`-based liveness polling could never tell it apart from
// "still running" (a zombie still answers signal-0).
async fn uninstall_refuses_while_the_runtime_is_running() {
    use std::os::unix::process::CommandExt;

    let (_tmp, paths, _source) = fixture();
    // A "PHP 8.4.24" whose php-fpm is a copy of /bin/sleep, adopted as a running orphan.
    let dir = paths.service_dir("php", "8.4.24");
    std::fs::create_dir_all(dir.join("sbin")).unwrap();
    std::fs::copy("/bin/sleep", dir.join("sbin/php-fpm")).unwrap();
    fsx::set_mode(&dir.join("sbin/php-fpm"), 0o755).unwrap();
    crate::services::traits::mark_installed(&dir).unwrap();
    // Its own process-group leader: the supervisor stops services with `killpg`, which
    // only reaches a process whose pgid is its own pid.
    let mut child = std::process::Command::new(dir.join("sbin/php-fpm"))
        .arg("30")
        .process_group(0)
        .spawn()
        .unwrap();
    crate::process::pidfile::write_pid(&paths.service_pid_file("php-8.4"), child.id()).unwrap();
    let reaper = std::thread::spawn(move || {
        let _ = child.wait();
    });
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
    let sup = state.supervisor().unwrap();
    sup.adopt_orphans();
    assert!(sup.is_running("php-8.4"));

    let err = uninstall_package(&state, "php", "8.4.24", false)
        .await
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Conflict);

    sup.stop("php-8.4").await.unwrap();
    uninstall_package(&state, "php", "8.4.24", false)
        .await
        .unwrap();
    reaper.join().unwrap();
}

#[tokio::test]
async fn uninstalling_a_php_series_a_site_uses_is_refused() {
    let (_tmp, state, paths) = state_with_fake_php();
    let site = crate::sites::model::Site {
        id: "shop".into(),
        name: "Shop".into(),
        domain: "shop.test".into(),
        aliases: Vec::new(),
        path: paths.www().join("shop"),
        public_path: "public".into(),
        kind: crate::sites::model::SiteKind::Laravel,
        php: Some("8.4".into()),
        ssl: false,
        force_https: false,
        max_body_size: "256m".into(),
        created_at: "2026-09-17T10:00:00+03:00".into(),
    };
    crate::sites::store::save(&paths, &[site]).unwrap();

    let err = uninstall_package(&state, "php", "8.4.24", false)
        .await
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Conflict);
    assert!(err.message.contains("shop.test"), "{}", err.message);

    // …and the same uninstall goes through once no site claims the series.
    crate::sites::store::save(&paths, &[]).unwrap();
    uninstall_package(&state, "php", "8.4.24", false)
        .await
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_php_uninstall_guard_reads_the_site_list_under_the_sites_lock() {
    let (_tmp, state, paths) = state_with_fake_php();
    let site = crate::sites::model::Site {
        id: "shop".into(),
        name: "Shop".into(),
        domain: "shop.test".into(),
        aliases: Vec::new(),
        path: paths.www().join("shop"),
        public_path: "public".into(),
        kind: crate::sites::model::SiteKind::Laravel,
        php: Some("8.4".into()),
        ssl: false,
        force_https: false,
        max_body_size: "256m".into(),
        created_at: "2026-09-17T10:00:00+03:00".into(),
    };
    crate::sites::store::save(&paths, &[site]).unwrap();

    let held = state.sites_ops.lock().await;
    let raced = tokio::time::timeout(
        Duration::from_millis(250),
        uninstall_package(&state, "php", "8.4.24", false),
    )
    .await;

    assert!(
        raced.is_err(),
        "the guard's site read must wait for whatever mutation holds sites_ops, \
         or it decides on a list that is already stale"
    );
    drop(held);

    let err = uninstall_package(&state, "php", "8.4.24", false)
        .await
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Conflict);
    assert!(err.message.contains("shop.test"), "{}", err.message);
}

#[tokio::test]
async fn the_php_uninstall_guard_stays_permissive_when_the_site_list_is_unreadable() {
    let (_tmp, state, paths) = state_with_fake_php();
    std::fs::write(paths.sites_file(), b"{ this is not json").unwrap();

    uninstall_package(&state, "php", "8.4.24", false)
        .await
        .expect("an unreadable sites.json must not wedge the installer");

    assert!(!paths.service_dir("php", "8.4.24").exists());
}

/// An install plans its steps from what is there when it starts. Removing a version (and, with
/// "verileri de sil", the MySQL data directory) underneath it would leave the new one broken.
#[tokio::test]
async fn uninstall_refuses_while_another_version_is_being_installed() {
    let (_tmp, paths, source) = fixture();
    let dir = paths.service_dir(FAKE_ID, FAKE_VERSION);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(PAYLOAD), b"payload").unwrap();
    crate::services::traits::mark_installed(&dir).unwrap();
    let state = state_with(&paths, source, false);
    state.installing.lock().unwrap().insert(FAKE_ID.into());

    let err = uninstall_package(&state, FAKE_ID, FAKE_VERSION, true)
        .await
        .unwrap_err();

    assert_eq!(err.kind, ErrorKind::Conflict);
    assert!(dir.is_dir(), "nothing was removed");

    state.installing.lock().unwrap().clear();
    uninstall_package(&state, FAKE_ID, FAKE_VERSION, true)
        .await
        .unwrap();
    assert!(!dir.exists());
    assert!(
        state.installing.lock().unwrap().is_empty(),
        "claim released"
    );
}

/// "Eski sürümleri sil": what nothing uses goes, what is in use stays, and one that cannot go
/// does not keep the others.
#[tokio::test(flavor = "multi_thread")]
async fn remove_replaced_takes_the_old_versions_and_continues_past_a_failure() {
    let (_tmp, state, paths) = state_with_fake_php();
    for version in ["8.4.26", "8.4.27", "8.4.28", "8.3.37"] {
        let dir = paths.service_dir("php", version);
        std::fs::create_dir_all(dir.join("sbin")).unwrap();
        std::fs::write(dir.join("sbin/php-fpm"), b"x").unwrap();
        crate::services::traits::mark_installed(&dir).unwrap();
    }
    crate::services::testkit::mysqld(&paths, "8.4.12");
    crate::services::testkit::mysqld(&paths, "8.4.13");
    // The first of the two in the registry, so that the second one proves it went on.
    state.installing.lock().unwrap().insert("php".into());

    let err = remove_replaced(&state).await.unwrap_err();

    assert_eq!(err.kind, ErrorKind::Conflict, "PHP is being installed");
    let left = |id: &str| {
        crate::services::traits::installed_versions_in(
            &paths.service_root(id),
            crate::services::traits::INSTALLED_MARKER,
        )
        .into_iter()
        .map(|(v, _)| v)
        .collect::<Vec<_>>()
    };
    assert_eq!(left("php").len(), 5);
    assert_eq!(left("mysql"), ["8.4.13"]);

    state.installing.lock().unwrap().clear();
    remove_replaced(&state).await.unwrap();
    assert_eq!(left("php"), ["8.4.28", "8.3.37"]);
}

/// Going back to the older version with "ayarları da sil" ticked must not take the settings from
/// the version that is left.
#[tokio::test]
async fn data_another_version_uses_is_never_purged() {
    let (_tmp, state, paths) = state_with_fake_php();
    for version in ["5.2.2", "5.2.3"] {
        let dir = paths.service_dir("phpmyadmin", version);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("index.php"), b"x").unwrap();
        crate::services::traits::mark_installed(&dir).unwrap();
    }
    // Not `config.inc.php`: that one is rendered again after every removal.
    let mine = paths.phpmyadmin_config_dir().join("mine.php");
    std::fs::create_dir_all(paths.phpmyadmin_config_dir()).unwrap();
    std::fs::write(&mine, b"<?php").unwrap();
    assert_eq!(
        state
            .registry
            .get("phpmyadmin")
            .unwrap()
            .installed(&paths)
            .len(),
        2
    );

    uninstall_package(&state, "phpmyadmin", "5.2.3", true)
        .await
        .unwrap();

    assert!(mine.is_file());
}
