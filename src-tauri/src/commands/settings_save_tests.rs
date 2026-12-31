use super::testkit::{apply_patch, events, root_with_nginx, scratch, state_for, APP_VERSION};
use super::*;
use crate::autostart::LoginItemState;
use crate::core::config::{AppConfig, ConfigStore};
use crate::core::paths::Paths;
use crate::services::traits::mark_installed;
use std::time::Duration;

/// M1: only `tlds` and `ports` reach nginx's `listen` lines, phpMyAdmin's `server_name` and
/// the `_default` certificate's SANs. Everything else a patch can touch is read straight
/// from the config, so it must not cost a render.
#[test]
fn only_a_tld_or_port_change_asks_for_a_re_render() {
    let base = AppConfig::default();
    assert!(!needs_reconfigure(&base, &base.clone()));

    let mut tlds = base.clone();
    tlds.tlds.push("localdev".into());
    assert!(needs_reconfigure(&base, &tlds));

    let mut https = base.clone();
    https.ports.https = 8443;
    assert!(needs_reconfigure(&base, &https));

    let mut dns = base.clone();
    dns.ports.dns = 5300;
    assert!(needs_reconfigure(&base, &dns));

    let mut cosmetic = base.clone();
    cosmetic.theme = crate::core::config::Theme::Dark;
    cosmetic.language = "en".into();
    assert!(!needs_reconfigure(&base, &cosmetic));
}

/// The three TLD-**removal** tests that used to live here drove `update_blocking`, which can no
/// longer see a `tlds` patch at all. Two of them have equivalents on the real door
/// (`commands::dns::tests::removing_a_tld_{a_site_uses_is_a_conflict_and_never_prompts,
/// no_site_uses_is_not_blocked}`, plus `sites::queries_tests` for the alias rule) and were
/// deleted; the unreadable-`sites.json` one moved to `commands/dns_tests.rs`. What is still a
/// settings concern is the other half of that test: a broken `sites.json` must not wedge an
/// unrelated settings change — and now it provably cannot, because the settings path no longer
/// reads the file at all.
#[test]
fn a_broken_sites_json_cannot_wedge_an_unrelated_settings_change() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let store = ConfigStore::load_or_default(&paths).unwrap();
    std::fs::write(paths.sites_file(), "{ not json").unwrap();

    let saved = apply_patch(&store, serde_json::json!({ "theme": "dark" })).unwrap();

    assert_eq!(saved.theme, crate::core::config::Theme::Dark);
}

/// Every site's `url`/`httpUrl`/`httpsUrl` is computed from `config.ports`, so a port (or TLD)
/// change that triggered a re-render has to tell the site surfaces too — `settings:changed`
/// alone leaves them showing addresses that no longer work.
#[tokio::test(flavor = "multi_thread")]
async fn a_port_change_announces_sites_changed_and_a_cosmetic_one_does_not() {
    let (_tmp, paths) = root_with_nginx();
    let (state, sink) = state_for(&paths);
    let (home, resolver) = scratch();

    update_checked(
        &state,
        serde_json::json!({ "theme": "dark" }),
        APP_VERSION,
        home.path(),
        resolver.path(),
        LoginItemState::default(),
    )
    .await
    .unwrap();
    assert_eq!(
        events(&sink),
        [crate::core::events::SETTINGS_CHANGED],
        "a cosmetic patch renders nothing, so no site address moved"
    );

    update_checked(
        &state,
        serde_json::json!({ "ports": { "https": 8443 } }),
        APP_VERSION,
        home.path(),
        resolver.path(),
        LoginItemState::default(),
    )
    .await
    .unwrap();

    assert_eq!(
        events(&sink),
        [
            crate::core::events::SETTINGS_CHANGED,
            crate::core::events::SETTINGS_CHANGED,
            crate::core::events::SITES_CHANGED,
        ],
    );
}

// ---- Plan 06, Task 8: the view, the password, the PATH toggle and the uninstall plan ----

/// A root with nginx, PHP **and** MySQL: `settings::consequences::plan` gates `MysqlCnfPort` on
/// `facts.mysql_installed`, so the end-to-end save test needs a database to have a consequence
/// at all (audit X6).
fn root_with_nginx_and_mysql() -> (tempfile::TempDir, Paths) {
    let (tmp, paths) = root_with_nginx();
    let mysql = paths.service_dir("mysql", "8.4.11");
    std::fs::create_dir_all(mysql.join("bin")).unwrap();
    std::fs::write(mysql.join("bin/mysqld"), b"").unwrap();
    mark_installed(&mysql).unwrap();
    crate::mysql::cnf::ensure_my_cnf(&paths, "8.4", &mysql, 3306).unwrap();
    (tmp, paths)
}

/// Plan 04 backlog: the DNS-port rule runs before the duplicate-port rule, so the message names
/// the half the user can act on instead of the vaguer collision.
#[test]
fn a_dns_port_below_1024_says_so_even_when_it_collides() {
    // 80 and 443 collide with nginx *and* need root; the message names the half the user can
    // do something about.
    for port in [80, 443] {
        let mut c = AppConfig::default();
        c.ports.dns = port;
        let err = validate_config(&c).unwrap_err();
        assert_eq!(err.message, "DNS portu 1024'ten küçük olamaz", "{port}");
    }
    // A collision that is *not* below 1024 still reports the collision — the brief's third case
    // (3306) is one of these, not a DNS-port case.
    for c in [
        AppConfig {
            ports: crate::core::config::Ports {
                dns: 3306,
                ..crate::core::config::Ports::default()
            },
            ..AppConfig::default()
        },
        AppConfig {
            ports: crate::core::config::Ports {
                https: 80,
                ..crate::core::config::Ports::default()
            },
            ..AppConfig::default()
        },
    ] {
        assert_eq!(
            validate_config(&c).unwrap_err().message,
            "Portlar birbirinden farklı olmalı"
        );
    }
}

/// Tasks 9 and 10 rebuild the native menus from `AppConfig.language` when `settings:changed`
/// arrives, so the emit has to stay unconditional — and a cosmetic change must still not
/// announce a site move.
#[tokio::test(flavor = "multi_thread")]
async fn a_language_change_emits_settings_changed() {
    let (_tmp, paths) = root_with_nginx();
    let (state, sink) = state_for(&paths);
    let (home, resolver) = scratch();

    let saved = update_checked(
        &state,
        serde_json::json!({ "language": "en" }),
        APP_VERSION,
        home.path(),
        resolver.path(),
        LoginItemState::default(),
    )
    .await
    .unwrap();

    assert_eq!(saved.view.config.language, "en");
    assert!(saved.consequences.is_empty(), "{:?}", saved.consequences);
    assert_eq!(events(&sink), [crate::core::events::SETTINGS_CHANGED]);
    assert!(
        paths.nginx_config_dir().join("nginx.conf").is_file(),
        "the generated files are written again, in the new language"
    );

    let err = update_checked(
        &state,
        serde_json::json!({ "language": "de" }),
        APP_VERSION,
        home.path(),
        resolver.path(),
        LoginItemState::default(),
    )
    .await
    .unwrap_err();

    assert_eq!(err.message, "Desteklenmeyen dil");
    assert_eq!(state.runtime().unwrap().config.get().language, "en");
}

/// The end-to-end one. It runs the real command body, so it also proves the sites lock is taken
/// exactly once: a second acquisition would hang here rather than fail, which is why it is a
/// multi-threaded test and a hang is the failure.
#[tokio::test(flavor = "multi_thread")]
async fn a_port_change_saves_first_and_reports_what_is_pending() {
    let (_tmp, paths) = root_with_nginx_and_mysql();
    let (state, _sink) = state_for(&paths);
    let (home, resolver) = scratch();
    state
        .runtime()
        .unwrap()
        .config
        .update(|c| c.mysql.active_version = Some("8.4".into()))
        .unwrap();

    let saved = tokio::time::timeout(
        Duration::from_secs(20),
        update_checked(
            &state,
            serde_json::json!({ "ports": { "mysql": 3399 } }),
            APP_VERSION,
            home.path(),
            resolver.path(),
            LoginItemState::default(),
        ),
    )
    .await
    .expect("a second sites_ops acquisition would hang here")
    .unwrap();

    assert_eq!(saved.view.config.ports.mysql, 3399);
    assert_eq!(
        state.runtime().unwrap().config.get().ports.mysql,
        3399,
        "the save comes first and is the single truth"
    );
    assert!(
        saved
            .applied
            .contains(&crate::settings::consequences::ConsequenceKind::MysqlCnfPort),
        "{saved:?}",
    );
    assert!(saved.pending.is_empty(), "{:?}", saved.pending);
    let cnf = std::fs::read_to_string(paths.mysql_cnf("8.4")).unwrap();
    assert_eq!(crate::mysql::cnf::read_port(&cnf), Some(3399));
    assert_eq!(
        cnf.matches("port = 3399").count(),
        2,
        "[mysqld] and [client]: {cnf}"
    );
}
