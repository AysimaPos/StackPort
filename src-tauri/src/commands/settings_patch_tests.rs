use super::testkit::apply_patch;
use super::*;
use crate::core::config::{valid_size, AppConfig, ConfigStore};
use crate::core::paths::Paths;

/// M6: the DNS server binds `127.0.0.1:<ports.dns>`, and macOS refuses a loopback bind
/// below 1024 to a non-root process — so a port that can never work has to be refused at
/// the settings form, not with an EACCES from the server much later.
#[test]
fn validate_rejects_a_dns_port_that_would_need_root() {
    // 80/443/3306 collide with the other services as well, and the DNS-port rule now runs
    // first on purpose — see `a_dns_port_below_1024_says_so_even_when_it_collides`.
    for port in [1, 53, 81, 1023] {
        let mut c = AppConfig::default();
        c.ports.dns = port;
        let err = validate_config(&c).unwrap_err();
        assert_eq!(err.message, "DNS portu 1024'ten küçük olamaz", "{port}");
        assert_eq!(err.hint.as_deref(), Some("35353 gibi yüksek bir port seç"));
    }
    let mut c = AppConfig::default();
    c.ports.dns = 1024;
    assert!(validate_config(&c).is_ok());
}

#[test]
fn a_rejected_patch_leaves_the_stored_config_untouched() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let store = ConfigStore::load_or_default(&paths).unwrap();
    apply_patch(&store, serde_json::json!({ "language": "en" })).unwrap();
    let before = std::fs::read_to_string(paths.config_file()).unwrap();

    let err = apply_patch(&store, serde_json::json!({ "ports": { "https": 80 } })).unwrap_err();

    assert_eq!(err.kind, crate::core::errors::ErrorKind::InvalidInput);
    assert_eq!(store.get().ports.https, 443);
    assert_eq!(store.get().language, "en");
    assert_eq!(
        std::fs::read_to_string(paths.config_file()).unwrap(),
        before
    );
}

#[test]
fn a_patch_merges_onto_the_config_held_by_the_store() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let store = ConfigStore::load_or_default(&paths).unwrap();
    // another writer got there first
    store
        .update(|c| c.default_php = Some("8.4".into()))
        .unwrap();

    let saved = apply_patch(&store, serde_json::json!({ "theme": "dark" })).unwrap();

    assert_eq!(saved.theme, crate::core::config::Theme::Dark);
    assert_eq!(saved.default_php.as_deref(), Some("8.4"));
}

#[test]
fn merge_patch_is_deep_for_objects() {
    let base = serde_json::json!({ "ports": { "http": 80, "https": 443 }, "tlds": ["test"] });
    let patch = serde_json::json!({ "ports": { "http": 8080 }, "tlds": ["test", "localhost"] });
    let out = merge_patch(base, &patch);
    assert_eq!(out["ports"]["http"], 8080);
    assert_eq!(out["ports"]["https"], 443);
    assert_eq!(out["tlds"].as_array().unwrap().len(), 2);
}

/// RFC 7386: a `null` in a merge patch **removes** the key rather than assigning null. The
/// frontend's `ConfigPatch` is a deep partial, and `JSON.stringify` turns an explicitly cleared
/// optional into `null` — which used to reach serde as a type mismatch and fail the whole save.
#[test]
fn a_null_in_a_patch_removes_the_key() {
    let base = serde_json::json!({
        "ssl": { "firefoxEnterpriseEnabledByUs": true, "other": 1 },
        "theme": "dark"
    });
    let out = merge_patch(
        base,
        &serde_json::json!({ "ssl": { "firefoxEnterpriseEnabledByUs": null } }),
    );
    let ssl = out["ssl"].as_object().unwrap();
    assert!(!ssl.contains_key("firefoxEnterpriseEnabledByUs"));
    assert_eq!(ssl["other"], 1, "the surrounding keys are untouched");
    assert_eq!(out["theme"], "dark");
}

#[test]
fn a_null_for_an_absent_key_changes_nothing() {
    let base = serde_json::json!({ "ports": { "http": 80 } });
    let out = merge_patch(base.clone(), &serde_json::json!({ "defaultPhp": null }));
    assert_eq!(out, base);
}

#[test]
fn objects_merge_and_arrays_replace() {
    let base = serde_json::json!({ "ports": { "http": 80, "https": 443 }, "tlds": ["a", "b"] });
    let out = merge_patch(
        base,
        &serde_json::json!({ "ports": { "http": 8080 }, "tlds": ["c"] }),
    );
    assert_eq!(out["ports"]["http"], 8080);
    assert_eq!(out["ports"]["https"], 443, "objects merge");
    assert_eq!(out["tlds"], serde_json::json!(["c"]), "arrays replace");
}

/// Review fix round 1, I3: RFC 7386 removal would otherwise open a hole in the
/// `mysql/rootPassword` guard. `{"mysql": null}` removes the whole group, `AppConfig`'s
/// container-level `#[serde(default)]` rebuilds it, and `root_password` silently becomes `""`
/// while the real server still wants the old one. The same shape would reset `ports` (nginx
/// back to 80/443) or `setup` (the wizard re-opens), so an object group may only ever be
/// patched with an object.
#[test]
fn an_object_group_cannot_be_deleted_or_replaced_by_a_scalar() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let store = ConfigStore::load_or_default(&paths).unwrap();
    store
        .update(|c| c.mysql.root_password = "gizli".into())
        .unwrap();

    for patch in [
        serde_json::json!({ "mysql": null }),
        serde_json::json!({ "ports": 5 }),
        serde_json::json!({ "setup": null }),
        serde_json::json!({ "nginx": "default" }),
        serde_json::json!({ "ssl": null }),
        serde_json::json!({ "restartPolicy": null }),
    ] {
        let err = apply_patch(&store, patch.clone()).unwrap_err();
        assert_eq!(
            err.kind,
            crate::core::errors::ErrorKind::InvalidInput,
            "{patch}"
        );
        assert_eq!(err.message, "Ayar grupları silinemez", "{patch}");
    }
    assert_eq!(
        store.get().mysql.root_password,
        "gizli",
        "and nothing was saved"
    );
    // A patch that really does set a field inside a group still works.
    let saved = apply_patch(&store, serde_json::json!({ "ports": { "http": 8080 } })).unwrap();
    assert_eq!(saved.ports.http, 8080);
    assert_eq!(saved.mysql.root_password, "gizli");
}

/// End to end: the cleared keys reach the store, fall back to their serde defaults and the save
/// goes through. `defaultPhp` is an `Option` and survived an assigned null on its own;
/// `ssl.firefoxEnterpriseEnabledByUs` is a `bool`, and that null used to fail the **whole**
/// save with "Ayarlar geçersiz" — one cleared field taking every other change down with it.
#[test]
fn a_cleared_optional_no_longer_fails_the_whole_save() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let store = ConfigStore::load_or_default(&paths).unwrap();
    store
        .update(|c| {
            c.default_php = Some("8.4".into());
            c.ssl.firefox_enterprise_enabled_by_us = true;
        })
        .unwrap();

    let saved = apply_patch(
        &store,
        serde_json::json!({
            "defaultPhp": null,
            "ssl": { "firefoxEnterpriseEnabledByUs": null },
            "theme": "dark"
        }),
    )
    .unwrap();

    assert_eq!(saved.default_php, None, "the optional really was cleared");
    assert!(!saved.ssl.firefox_enterprise_enabled_by_us, "and the flag");
    assert_eq!(saved.theme, crate::core::config::Theme::Dark);
}

#[test]
fn validate_rejects_duplicate_ports_and_bad_tlds() {
    let mut c = AppConfig::default();
    c.ports.https = 80;
    assert!(validate_config(&c).is_err());
    let c = AppConfig {
        tlds: vec!["local".into()],
        ..AppConfig::default()
    };
    assert!(validate_config(&c).is_err());
    let c = AppConfig {
        tlds: vec!["Test!".into()],
        ..AppConfig::default()
    };
    assert!(validate_config(&c).is_err());
    let c = AppConfig {
        tlds: vec!["a".repeat(64)],
        ..AppConfig::default()
    };
    assert!(validate_config(&c).is_err());
    let c = AppConfig {
        language: "de".into(),
        ..AppConfig::default()
    };
    assert!(validate_config(&c).is_err());
    assert!(validate_config(&AppConfig::default()).is_ok());
}

#[test]
fn validate_rejects_bad_nginx_settings_and_accepts_good_ones() {
    let mut c = AppConfig::default();
    c.nginx.worker_processes = 0;
    assert!(validate_config(&c).is_err());
    let mut c = AppConfig::default();
    c.nginx.worker_processes = 17;
    assert!(validate_config(&c).is_err());
    let mut c = AppConfig::default();
    c.nginx.client_max_body_size = "256 mb".into();
    assert!(validate_config(&c).is_err());
    let mut c = AppConfig::default();
    c.nginx.client_max_body_size = "".into();
    assert!(validate_config(&c).is_err());
    let mut c = AppConfig::default();
    c.nginx.keepalive_timeout = 3601;
    assert!(validate_config(&c).is_err());
    let mut c = AppConfig::default();
    c.nginx.php_my_admin_client_max_body_size = "256 mb".into();
    assert!(validate_config(&c).is_err());
    let mut c = AppConfig::default();
    c.nginx.php_my_admin_client_max_body_size = "1g".into();
    assert!(validate_config(&c).is_ok());
    let mut c = AppConfig::default();
    c.nginx.client_max_body_size = "1g".into();
    c.nginx.php_my_admin_client_max_body_size = "0".into();
    c.nginx.worker_processes = 16;
    c.nginx.keepalive_timeout = 0;
    assert!(validate_config(&c).is_ok());
    assert!(valid_size("512k") && valid_size("10") && !valid_size("k") && !valid_size("1mb"));
}

#[test]
fn a_patch_that_carries_the_root_password_is_refused_before_anything_is_merged() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let store = ConfigStore::load_or_default(&paths).unwrap();

    let err = update_blocking(
        &store,
        &serde_json::json!({ "language": "en", "mysql": { "rootPassword": "x" } }),
    )
    .unwrap_err();

    assert_eq!(err.kind, crate::core::errors::ErrorKind::InvalidInput);
    assert!(
        err.message.contains("MySQL root şifresi"),
        "{}",
        err.message
    );
    assert_eq!(err.hint.as_deref(), Some("MySQL sayfasından değiştir"));
    assert_eq!(store.get().language, "tr", "nothing was merged");
    assert_eq!(store.get().mysql.root_password, "");
}

#[test]
fn a_patch_that_only_changes_the_active_mysql_version_is_fine() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let store = ConfigStore::load_or_default(&paths).unwrap();

    let saved = apply_patch(
        &store,
        serde_json::json!({ "mysql": { "activeVersion": "8.4" } }),
    )
    .unwrap();

    assert_eq!(saved.mysql.active_version.as_deref(), Some("8.4"));
}
