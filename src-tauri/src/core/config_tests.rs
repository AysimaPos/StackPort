use super::*;
use crate::core::paths::Paths;

#[test]
fn defaults_match_spec() {
    let c = AppConfig::default();
    assert_eq!(c.version, 1);
    assert_eq!(c.language, "tr");
    assert_eq!(
        c.ports,
        Ports {
            http: 80,
            https: 443,
            mysql: 3306,
            dns: 35353
        }
    );
    assert_eq!(c.tlds, vec!["test".to_string()]);
    assert!(c.mysql.root_password.is_empty());
    assert_eq!(c.restart_policy.max_restarts, 3);
    assert!(!c.setup.completed);
}

#[test]
fn missing_fields_fall_back_to_defaults() {
    let c: AppConfig = serde_json::from_str(r#"{"version":1,"language":"en"}"#).unwrap();
    assert_eq!(c.language, "en");
    assert_eq!(c.ports.http, 80);
    assert_eq!(c.window_mode, WindowMode::Maximized);
}

/// Everything the backend says follows the configured language: from the moment the file is read,
/// and from the moment a change is stored — but not when storing it failed.
#[test]
fn the_store_sets_the_language_the_app_speaks() {
    use crate::core::lang::{self, Language};
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let store = ConfigStore::load_or_default(&paths).unwrap();
    assert_eq!(lang::current(), Language::Tr);

    store.update(|c| c.language = "en".into()).unwrap();
    assert_eq!(lang::current(), Language::En);

    let refused = store.try_update(|c| {
        c.language = "tr".into();
        Err::<(), _>(crate::core::errors::AppError::invalid("no"))
    });
    assert!(refused.is_err());
    assert_eq!(lang::current(), Language::En);

    lang::set(Language::Tr);
    ConfigStore::load_or_default(&paths).unwrap();
    assert_eq!(lang::current(), Language::En, "read back at the next start");
    lang::set(Language::Tr);
}

#[test]
fn store_round_trips_and_backs_up() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let store = ConfigStore::load_or_default(&paths).unwrap();
    assert!(paths.config_file().exists());
    let updated = store
        .update(|c| c.default_php = Some("8.4".into()))
        .unwrap();
    assert_eq!(updated.default_php.as_deref(), Some("8.4"));
    let reloaded = ConfigStore::load_or_default(&paths).unwrap();
    assert_eq!(reloaded.get().default_php.as_deref(), Some("8.4"));
    assert_eq!(std::fs::read_dir(paths.backups()).unwrap().count(), 1);
}

#[test]
fn concurrent_updates_do_not_lose_writes() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let store = ConfigStore::load_or_default(&paths).unwrap();

    std::thread::scope(|scope| {
        scope.spawn(|| {
            store
                .update(|c| c.default_php = Some("8.4".into()))
                .unwrap();
        });
        scope.spawn(|| {
            store.update(|c| c.language = "en".into()).unwrap();
        });
    });

    let reloaded = ConfigStore::load_or_default(&paths).unwrap();
    let config = reloaded.get();
    assert_eq!(config.default_php.as_deref(), Some("8.4"));
    assert_eq!(config.language, "en");
}

#[test]
fn try_update_leaves_everything_untouched_when_the_mutation_fails() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let store = ConfigStore::load_or_default(&paths).unwrap();
    let before = std::fs::read_to_string(paths.config_file()).unwrap();

    let err = store
        .try_update(|c| {
            c.language = "de".into();
            Err(AppError::invalid("Desteklenmeyen dil"))
        })
        .unwrap_err();

    assert_eq!(err.message, "Desteklenmeyen dil");
    assert_eq!(store.get().language, "tr");
    assert_eq!(
        std::fs::read_to_string(paths.config_file()).unwrap(),
        before
    );
    assert_eq!(std::fs::read_dir(paths.backups()).unwrap().count(), 0);
}

#[test]
fn pointer_round_trip() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("app.json");
    assert!(load_pointer_from(&file).unwrap().is_none());
    save_pointer_to(&file, std::path::Path::new("/Applications/StackPort")).unwrap();
    let p = load_pointer_from(&file).unwrap().unwrap();
    assert_eq!(
        p.root_path,
        std::path::PathBuf::from("/Applications/StackPort")
    );
}

#[test]
fn nginx_settings_default_and_old_files_without_them_load() {
    let c: AppConfig = serde_json::from_str(r#"{"version":1,"language":"tr"}"#).unwrap();
    assert_eq!(c.nginx, NginxSettings::default());
    assert_eq!(c.nginx.worker_processes, 2);
    assert_eq!(c.nginx.client_max_body_size, "256m");
    assert_eq!(c.nginx.php_my_admin_client_max_body_size, "256m");
    assert!(c.nginx.gzip);
    assert_eq!(c.nginx.keepalive_timeout, 65);
    let v = serde_json::to_value(&c).unwrap();
    assert_eq!(v["nginx"]["clientMaxBodySize"], "256m");
    assert_eq!(v["nginx"]["phpMyAdminClientMaxBodySize"], "256m");
    assert_eq!(v["nginx"]["workerProcesses"], 2);
    assert_eq!(v["nginx"]["keepaliveTimeout"], 65);
}

#[test]
fn ssl_block_defaults_and_old_files_without_it_load() {
    let old: AppConfig = serde_json::from_str(r#"{"version":1}"#).unwrap();
    assert!(!old.ssl.firefox_enterprise_enabled_by_us);
    let json = serde_json::to_string(&AppConfig::default()).unwrap();
    assert!(
        json.contains(r#""ssl":{"firefoxEnterpriseEnabledByUs":false}"#),
        "{json}"
    );
}

#[test]
fn routable_tlds_drops_localhost_dedupes_and_keeps_first_occurrence_order() {
    let tlds: Vec<String> = ["test", "localhost", "localdev", "test", "shop"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    assert_eq!(
        routable_tlds(&tlds),
        vec![
            "test".to_string(),
            "localdev".to_string(),
            "shop".to_string()
        ]
    );
    assert_eq!(
        routable_tlds(&["localhost".to_string()]),
        Vec::<String>::new()
    );
    assert_eq!(routable_tlds(&[]), Vec::<String>::new());
}

/// nginx's own parser (`ngx_parse_offset`) rejects a size that overflows an `off_t`, so a number
/// big enough to overflow is not a valid size even though every character in it is legal.
#[test]
fn a_size_nginx_would_overflow_is_not_valid() {
    assert!(valid_size("0") && valid_size("256m") && valid_size("1g"));
    assert!(!valid_size("99999999999999999999"));
    assert!(!valid_size("99999999999g"));
    assert!(valid_size("8589934591g"));
    // nginx caps at NGX_MAX_OFF_T_VALUE (i64::MAX); one byte more is rejected by ngx_parse_offset.
    assert!(valid_size("9223372036854775807"));
    assert!(!valid_size("9223372036854775808"));
}

#[test]
fn an_out_of_range_worker_processes_reaches_validate_not_serde() {
    // The field is wide enough to hold whatever the form sends so the user gets the Turkish
    // range message from `validate()` instead of an opaque serde "invalid value" error.
    let c: AppConfig =
        serde_json::from_str(r#"{"version":1,"nginx":{"workerProcesses":300}}"#).unwrap();
    assert_eq!(c.nginx.worker_processes, 300);
    let err = c.nginx.validate().unwrap_err();
    assert!(err.message.contains("1 ile 16 arasında olmalı"), "{err:?}");
}

#[test]
fn autostart_is_on_for_a_new_service_and_stays_as_the_user_left_it() {
    let mut config = AppConfig::default();
    config.autostart_by_default("nginx");
    assert!(config.services["nginx"].autostart);

    config.services.get_mut("nginx").unwrap().autostart = false;
    config.autostart_by_default("nginx");
    assert!(!config.services["nginx"].autostart);
}
