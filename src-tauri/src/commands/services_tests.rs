use super::*;
use crate::core::config::{AppConfig, ConfigStore};
use crate::core::events::RecordingSink;
use crate::core::paths::Paths;
use crate::core::state::RuntimeCtx;
use crate::installer::manifest::Manifest;
use crate::services::registry::Registry;

#[test]
fn set_autostart_patch_touches_only_the_service() {
    let mut c = AppConfig::default();
    apply_autostart(&mut c, "nginx", true);
    assert!(c.services["nginx"].autostart);
    apply_autostart(&mut c, "nginx", false);
    assert!(!c.services["nginx"].autostart);
    assert!(!c.services.contains_key("php-8.4"));
}

/// A configured `AppState` over a temp root holding one real, discoverable runtime
/// (nginx), so both a supervisor id and the DNS id are valid to act on.
pub(crate) fn state_with_nginx() -> (tempfile::TempDir, AppState) {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let dir = paths.service_dir("nginx", "1.30.5");
    std::fs::create_dir_all(dir.join("bin")).unwrap();
    std::fs::write(dir.join("bin/nginx"), b"").unwrap();
    crate::services::traits::mark_installed(&dir).unwrap();

    let state = AppState::new(
        Arc::new(RecordingSink::default()),
        Arc::new(Manifest::bundled().unwrap()),
        Arc::new(Registry::default_registry()),
        crate::installer::download::http_client().unwrap(),
    );
    let config = Arc::new(ConfigStore::load_or_default(&paths).unwrap());
    config
        .update(|c| c.ports.dns = crate::dns::testkit::free_port())
        .unwrap();
    state.set_runtime(RuntimeCtx {
        paths: paths.clone(),
        config,
    });
    (tmp, state)
}

#[test]
fn all_statuses_lists_dns_first() {
    let (_tmp, state) = state_with_nginx();
    let list = all_statuses(&state).unwrap();
    let ids: Vec<&str> = list.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(
        ids.first(),
        Some(&DNS_ID),
        "DNS starts first, so it is listed first: {ids:?}"
    );
    assert!(ids.contains(&"nginx"), "{ids:?}");
    let dns = list.first().unwrap();
    assert_eq!(dns.name, "Yerleşik DNS");
    assert!(dns.autostart, "DNS autostarts by default");
    assert!(!dns.supports_reload);
    let nginx = list.iter().find(|s| s.id == "nginx").unwrap();
    assert!(nginx.supports_reload, "nginx reloads with SIGHUP");
}

#[tokio::test(flavor = "multi_thread")]
async fn set_autostart_accepts_dns_and_still_rejects_unknown_ids() {
    let (_tmp, state) = state_with_nginx();

    let off = set_autostart_checked(&state, DNS_ID, false).await.unwrap();
    assert_eq!(off.id, DNS_ID);
    assert!(!off.autostart);
    assert!(!state.runtime().unwrap().config.get().services[DNS_ID].autostart);

    let on = set_autostart_checked(&state, DNS_ID, true).await.unwrap();
    assert!(on.autostart);
    assert!(state.runtime().unwrap().config.get().services[DNS_ID].autostart);

    let err = set_autostart_checked(&state, "does-not-exist", true)
        .await
        .unwrap_err();
    assert_eq!(err.kind, crate::core::errors::ErrorKind::NotFound);
    assert!(!state
        .runtime()
        .unwrap()
        .config
        .get()
        .services
        .contains_key("does-not-exist"));
}

#[tokio::test(flavor = "multi_thread")]
async fn reloading_dns_is_invalid_input() {
    let (_tmp, state) = state_with_nginx();
    let err = reload_checked(&state, DNS_ID).await.unwrap_err();
    assert_eq!(err.kind, crate::core::errors::ErrorKind::InvalidInput);
    assert!(err.message.contains("yeniden başlat"), "{}", err.message);
    // A supervisor service still takes the normal path (nginx is not running here).
    let err = reload_checked(&state, "nginx").await.unwrap_err();
    assert_eq!(err.kind, crate::core::errors::ErrorKind::NotRunning);
}

#[tokio::test(flavor = "multi_thread")]
async fn set_autostart_rejects_an_unknown_service_before_touching_config() {
    let (_tmp, state) = state_with_nginx();

    let err = set_autostart_checked(&state, "does-not-exist", true)
        .await
        .unwrap_err();
    assert_eq!(err.kind, crate::core::errors::ErrorKind::NotFound);
    assert!(
        !state
            .runtime()
            .unwrap()
            .config
            .get()
            .services
            .contains_key("does-not-exist"),
        "an unknown id must never get a junk config entry"
    );

    let ok = set_autostart_checked(&state, "nginx", true).await.unwrap();
    assert!(ok.autostart);
    assert!(state.runtime().unwrap().config.get().services["nginx"].autostart);
}
