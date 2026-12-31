use super::*;
use crate::core::config::ConfigStore;
use crate::core::events::RecordingSink;
use crate::core::paths::Paths;
use crate::core::state::{AppState, RuntimeCtx};
use crate::installer::manifest::Manifest;
use crate::process::cmd::fake::{fail, FakeRunner};
use crate::services::registry::Registry;
use crate::services::traits::mark_installed;
use crate::settings::consequences::{Consequence, ConsequenceKind};
use std::sync::Arc;

/// A temp root with a fake PHP and a fake MySQL install, plus a scripted runner.
fn fixture(runner: Arc<FakeRunner>) -> (tempfile::TempDir, AppState, Paths) {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path().join("root"));
    paths.ensure_layout().unwrap();
    let php = paths.service_dir("php", "8.4.24");
    std::fs::create_dir_all(php.join("sbin")).unwrap();
    std::fs::create_dir_all(php.join("bin")).unwrap();
    std::fs::write(php.join("sbin/php-fpm"), b"").unwrap();
    std::fs::write(php.join("bin/php"), b"").unwrap();
    mark_installed(&php).unwrap();
    let mysql = paths.service_dir("mysql", "8.4.11");
    std::fs::create_dir_all(mysql.join("bin")).unwrap();
    std::fs::write(mysql.join("bin/mysqld"), b"").unwrap();
    mark_installed(&mysql).unwrap();
    crate::mysql::cnf::ensure_my_cnf(&paths, "8.4", &mysql, 3306).unwrap();

    let mut state = AppState::new(
        Arc::new(RecordingSink::default()),
        Arc::new(Manifest::bundled().unwrap()),
        Arc::new(Registry::default_registry()),
        crate::installer::download::http_client().unwrap(),
    );
    state.runner = runner;
    let config = Arc::new(ConfigStore::load_or_default(&paths).unwrap());
    config
        .update(|c| {
            c.default_php = Some("8.4".into());
            c.mysql.active_version = Some("8.4".into());
            c.ports.dns = crate::dns::testkit::free_port();
        })
        .unwrap();
    state.set_runtime(RuntimeCtx {
        paths: paths.clone(),
        config,
    });
    (tmp, state, paths)
}

/// A phpMyAdmin install laid out the way `installed_phpmyadmin` expects: `index.php` plus the
/// installed marker inside `services/phpmyadmin/<version>/`.
fn install_phpmyadmin(paths: &Paths) -> std::path::PathBuf {
    let dir = paths.service_dir("phpmyadmin", "5.2.3");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("index.php"), "<?php").unwrap();
    mark_installed(&dir).unwrap();
    dir
}

fn consequence(kind: ConsequenceKind, detail: &str, needs_admin: bool) -> Consequence {
    Consequence {
        kind,
        detail: detail.into(),
        needs_admin,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_mysql_port_consequence_rewrites_the_live_my_cnf() {
    let (_tmp, state, paths) = fixture(Arc::new(FakeRunner::new(vec![])));
    state
        .runtime()
        .unwrap()
        .config
        .update(|c| c.ports.mysql = 3399)
        .unwrap();

    let outcome = apply(
        &state,
        Path::new("/nonexistent-resolver"),
        &[consequence(
            ConsequenceKind::MysqlCnfPort,
            "3306 → 3399",
            false,
        )],
    )
    .await;

    assert_eq!(outcome.applied, vec![ConsequenceKind::MysqlCnfPort]);
    assert!(outcome.pending.is_empty(), "{outcome:?}");
    let cnf = std::fs::read_to_string(paths.mysql_cnf("8.4")).unwrap();
    assert_eq!(crate::mysql::cnf::read_port(&cnf), Some(3399));
    assert!(cnf.contains("[client]"), "the client section survived");
}

/// Addendum A1: phpMyAdmin's `config.inc.php` carries the same port, so a MySQL-port-only
/// change has to rewrite it too — otherwise phpMyAdmin keeps dialling the old port until some
/// later `configure_all` pass happens to run.
#[tokio::test(flavor = "multi_thread")]
async fn a_mysql_port_change_also_rewrites_phpmyadmins_config() {
    let (_tmp, state, paths) = fixture(Arc::new(FakeRunner::new(vec![])));
    let pma = install_phpmyadmin(&paths);
    state
        .runtime()
        .unwrap()
        .config
        .update(|c| c.ports.mysql = 3399)
        .unwrap();

    let outcome = apply(
        &state,
        Path::new("/nonexistent-resolver"),
        &[consequence(
            ConsequenceKind::MysqlCnfPort,
            "3306 → 3399",
            false,
        )],
    )
    .await;

    assert_eq!(outcome.applied, vec![ConsequenceKind::MysqlCnfPort]);
    let php =
        std::fs::read_to_string(paths.phpmyadmin_config_dir().join("config.inc.php")).unwrap();
    assert!(
        php.contains("$cfg['Servers'][$i]['port'] = 3399;"),
        "phpMyAdmin must follow the new port: {php}"
    );
    assert!(
        pma.join("config.inc.php").exists(),
        "and the install is still linked to it"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_php_shim_consequence_rewrites_bin_php() {
    let (_tmp, state, paths) = fixture(Arc::new(FakeRunner::new(vec![])));

    let outcome = apply(
        &state,
        Path::new("/nonexistent-resolver"),
        &[consequence(ConsequenceKind::PhpShimRerender, "8.4", false)],
    )
    .await;

    assert_eq!(outcome.applied, vec![ConsequenceKind::PhpShimRerender]);
    assert!(paths.bin().join("php").is_file());
    assert!(std::fs::read_to_string(paths.bin().join("php84"))
        .unwrap()
        .contains("8.4.24"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cancelled_password_dialog_lands_in_pending_and_nothing_else_is_lost() {
    // The resolver rewrite is last, so the two before it are already applied when it is refused.
    let runner = Arc::new(FakeRunner::new(vec![fail(
        1,
        "execution error: User canceled. (-128)",
    )]));
    let (_tmp, state, paths) = fixture(runner);
    let resolver_dir = tempfile::tempdir().unwrap();
    std::fs::write(
        resolver_dir.path().join("test"),
        crate::dns::resolver::expected_content(35353),
    )
    .unwrap();
    state
        .runtime()
        .unwrap()
        .config
        .update(|c| c.ports.mysql = 3399)
        .unwrap();

    let outcome = apply(
        &state,
        resolver_dir.path(),
        &[
            consequence(ConsequenceKind::MysqlCnfPort, "", false),
            consequence(ConsequenceKind::DnsRestart, "", false),
            consequence(ConsequenceKind::ResolverRewrite, "test", true),
        ],
    )
    .await;

    assert!(outcome.applied.contains(&ConsequenceKind::MysqlCnfPort));
    assert_eq!(outcome.pending.len(), 1, "{outcome:?}");
    assert_eq!(outcome.pending[0].kind, ConsequenceKind::ResolverRewrite);
    assert!(
        outcome.pending[0].cancelled,
        "a declined dialog is not a crash"
    );
    assert!(!outcome.pending[0].reason.is_empty());
    let cnf = std::fs::read_to_string(paths.mysql_cnf("8.4")).unwrap();
    assert_eq!(crate::mysql::cnf::read_port(&cnf), Some(3399));
}

/// Controller ruling Q5: nothing was done, so nothing may be reported as applied. It lands in
/// `pending` with a reason the page can show as a standing notice.
#[tokio::test(flavor = "multi_thread")]
async fn a_restart_needed_consequence_is_reported_without_touching_the_server() {
    let (_tmp, state, _paths) = fixture(Arc::new(FakeRunner::new(vec![])));
    let outcome = apply(
        &state,
        Path::new("/nonexistent-resolver"),
        &[consequence(ConsequenceKind::MysqlRestartNeeded, "", false)],
    )
    .await;
    assert!(outcome.applied.is_empty(), "{outcome:?}");
    assert_eq!(outcome.pending.len(), 1);
    assert_eq!(outcome.pending[0].kind, ConsequenceKind::MysqlRestartNeeded);
    assert!(!outcome.pending[0].cancelled);
    assert_eq!(
        outcome.pending[0].reason,
        "phpMyAdmin yeniden başlatmadan sonra bağlanır; Servisler sayfasından yeniden başlat",
        "ruling A2-4: the reason says WHY phpMyAdmin stops working, not only that a restart is due"
    );
}

/// Ruling R2: after the one-door TLD ruling `guard_tld_patch` refuses every `tlds` patch, so
/// `plan()`'s real callers can no longer produce this kind. The variant stays for the planner's
/// own preview, and **nothing applies it** — the dead arm that used to re-render nginx for it is
/// gone, so a hypothetical plan carrying only this kind does nothing and claims nothing.
#[tokio::test(flavor = "multi_thread")]
async fn a_certificate_reissue_is_preview_only_and_nothing_applies_it() {
    let (_tmp, state, paths) = fixture(Arc::new(FakeRunner::new(vec![])));

    let outcome = apply(
        &state,
        Path::new("/nonexistent-resolver"),
        &[consequence(
            ConsequenceKind::CertificateReissue,
            "test",
            false,
        )],
    )
    .await;

    assert!(outcome.applied.is_empty(), "{outcome:?}");
    assert!(outcome.pending.is_empty(), "{outcome:?}");
    assert!(
        !paths.nginx_config_dir().join("nginx.conf").exists(),
        "and nothing was re-rendered on its behalf"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_facts_describe_what_is_installed_and_what_is_on_disk() {
    let (_tmp, state, _paths) = fixture(Arc::new(FakeRunner::new(vec![])));
    let resolver_dir = tempfile::tempdir().unwrap();
    std::fs::write(
        resolver_dir.path().join("test"),
        crate::dns::resolver::expected_content(state.runtime().unwrap().config.get().ports.dns),
    )
    .unwrap();

    let facts = facts(&state, resolver_dir.path());

    assert!(facts.mysql_installed);
    assert!(!facts.mysql_running, "nothing was started in this test");
    assert!(!facts.nginx_installed, "the fixture installs no nginx");
    assert_eq!(facts.installed_resolver_tlds, vec!["test".to_string()]);
}

/// A8: `facts` walks `services/` twice and reads one resolver file per TLD, so it may not run on
/// a runtime worker. The split that moves it off is only useful if the filesystem half can be
/// **moved into** a `commands::blocking` body, which demands `Send + 'static` — so this test
/// gathers the sources, hands them to a real `spawn_blocking` (exactly what `commands::blocking`
/// is) and asserts the answer is the same one `facts` gives on this thread. A `FactsSources`
/// that captured `&AppState` would not compile here.
#[tokio::test(flavor = "multi_thread")]
async fn the_facts_can_be_gathered_here_and_read_off_the_disk_on_the_blocking_pool() {
    let (_tmp, state, _paths) = fixture(Arc::new(FakeRunner::new(vec![])));
    let resolver_dir = tempfile::tempdir().unwrap();
    std::fs::write(
        resolver_dir.path().join("test"),
        crate::dns::resolver::expected_content(state.runtime().unwrap().config.get().ports.dns),
    )
    .unwrap();
    let expected = facts(&state, resolver_dir.path());

    let sources = FactsSources::of(&state);
    let dir = resolver_dir.path().to_path_buf();
    let on_the_pool = crate::commands::blocking(move || Ok(facts_of(sources, &dir)))
        .await
        .unwrap();

    assert_eq!(on_the_pool, expected);
    assert!(on_the_pool.mysql_installed);
    assert_eq!(
        on_the_pool.installed_resolver_tlds,
        vec!["test".to_string()]
    );
}

/// No runtime yet (the setup wizard has not finished): the answer is the empty fact set, not a
/// panic and not a half-filled one — the same as before the split.
#[test]
fn facts_without_a_runtime_are_the_default_ones() {
    assert_eq!(
        facts_of(None, Path::new("/nope")),
        ConsequenceFacts::default()
    );
}
