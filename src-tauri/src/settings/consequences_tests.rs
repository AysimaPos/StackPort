use super::*;
use crate::core::config::{AppConfig, Theme, WindowMode};

fn facts() -> ConsequenceFacts {
    ConsequenceFacts {
        nginx_installed: true,
        nginx_running: true,
        mysql_installed: true,
        mysql_running: true,
        dns_running: true,
        installed_resolver_tlds: vec!["test".into()],
    }
}

fn kinds(list: &[Consequence]) -> Vec<ConsequenceKind> {
    list.iter().map(|c| c.kind).collect()
}

#[test]
fn an_unchanged_config_has_no_consequences() {
    let base = AppConfig::default();
    assert!(plan(&base, &base.clone(), &facts()).is_empty());
}

#[test]
fn cosmetic_settings_have_no_consequences() {
    let base = AppConfig::default();
    let mut after = base.clone();
    after.theme = Theme::Dark;
    after.language = "en".into();
    after.window_mode = WindowMode::Normal;
    after.start_hidden = !base.start_hidden;
    after.login_item = true;
    after.path_integration = true;
    after.restart_policy.max_restarts = 9;
    assert!(plan(&base, &after, &facts()).is_empty());
}

#[test]
fn an_http_port_change_re_renders_nginx_and_names_both_ports() {
    let base = AppConfig::default();
    let mut after = base.clone();
    after.ports.http = 8080;
    let list = plan(&base, &after, &facts());
    assert_eq!(kinds(&list), vec![ConsequenceKind::NginxRerender]);
    assert!(list[0].detail.contains("80 → 8080"), "{}", list[0].detail);
    assert!(!list[0].needs_admin);
}

#[test]
fn both_web_ports_at_once_are_one_consequence() {
    let base = AppConfig::default();
    let mut after = base.clone();
    after.ports.http = 8080;
    after.ports.https = 8443;
    let list = plan(&base, &after, &facts());
    assert_eq!(kinds(&list), vec![ConsequenceKind::NginxRerender]);
    assert!(list[0].detail.contains("80 → 8080") && list[0].detail.contains("443 → 8443"));
}

#[test]
fn without_nginx_a_port_change_has_nothing_to_re_render() {
    let base = AppConfig::default();
    let mut after = base.clone();
    after.ports.http = 8080;
    let list = plan(
        &base,
        &after,
        &ConsequenceFacts {
            nginx_installed: false,
            ..facts()
        },
    );
    assert!(list.is_empty(), "{list:?}");
}

#[test]
fn a_tld_change_re_renders_nginx_and_reissues_the_built_in_certificate() {
    let base = AppConfig::default();
    let mut after = base.clone();
    after.tlds = vec!["test".into(), "localdev".into()];
    let list = plan(&base, &after, &facts());
    assert_eq!(
        kinds(&list),
        vec![
            ConsequenceKind::NginxRerender,
            ConsequenceKind::CertificateReissue
        ]
    );
    assert!(list[1].detail.contains("localdev"));
    // without nginx the certificate is still reissued
    let list = plan(
        &base,
        &after,
        &ConsequenceFacts {
            nginx_installed: false,
            ..facts()
        },
    );
    assert_eq!(kinds(&list), vec![ConsequenceKind::CertificateReissue]);
}

#[test]
fn a_mysql_port_change_syncs_my_cnf_and_flags_a_restart_only_while_it_runs() {
    let base = AppConfig::default();
    let mut after = base.clone();
    after.ports.mysql = 3307;

    let list = plan(&base, &after, &facts());
    assert_eq!(
        kinds(&list),
        vec![
            ConsequenceKind::MysqlCnfPort,
            ConsequenceKind::MysqlRestartNeeded
        ]
    );
    assert!(list[0].detail.contains("3306 → 3307"));

    let stopped = plan(
        &base,
        &after,
        &ConsequenceFacts {
            mysql_running: false,
            ..facts()
        },
    );
    assert_eq!(kinds(&stopped), vec![ConsequenceKind::MysqlCnfPort]);

    let absent = plan(
        &base,
        &after,
        &ConsequenceFacts {
            mysql_installed: false,
            mysql_running: false,
            ..facts()
        },
    );
    assert!(absent.is_empty());
}

#[test]
fn a_dns_port_change_restarts_the_server_and_asks_for_the_resolver_files() {
    let base = AppConfig::default();
    let mut after = base.clone();
    after.ports.dns = 5300;

    let list = plan(&base, &after, &facts());
    assert_eq!(
        kinds(&list),
        vec![
            ConsequenceKind::DnsRestart,
            ConsequenceKind::ResolverRewrite
        ]
    );
    assert!(list[0].detail.contains("35353 → 5300"));
    assert!(list[1].detail.contains("test"));
    assert!(
        list[1].needs_admin,
        "rewriting /etc/resolver asks for a password"
    );

    // nothing installed under /etc/resolver yet: the server still restarts, no password needed
    let fresh = plan(
        &base,
        &after,
        &ConsequenceFacts {
            installed_resolver_tlds: Vec::new(),
            ..facts()
        },
    );
    assert_eq!(kinds(&fresh), vec![ConsequenceKind::DnsRestart]);
    assert!(
        fresh.iter().all(|c| !c.needs_admin),
        "the frontend reads `needsAdmin` per item, so that is what is asserted"
    );
}

#[test]
fn a_default_php_change_re_renders_the_shims() {
    let base = AppConfig {
        default_php: Some("8.4".into()),
        ..AppConfig::default()
    };
    let mut after = base.clone();
    after.default_php = Some("8.3".into());
    let list = plan(&base, &after, &facts());
    assert_eq!(kinds(&list), vec![ConsequenceKind::PhpShimRerender]);
    assert_eq!(list[0].detail, "8.3");
}

/// Clearing the default is a change too: `bin/php` then follows the newest installed series, so
/// the shims have to be written again — and the confirm modal has to say so.
#[test]
fn clearing_the_default_php_still_re_renders_the_shims() {
    let base = AppConfig {
        default_php: Some("8.4".into()),
        ..AppConfig::default()
    };
    let mut after = base.clone();
    after.default_php = None;
    let list = plan(&base, &after, &facts());
    assert_eq!(kinds(&list), vec![ConsequenceKind::PhpShimRerender]);
    assert_eq!(list[0].detail, AUTOMATIC_PHP);
    assert!(!list[0].needs_admin);
}

#[test]
fn everything_at_once_comes_out_in_the_documented_order() {
    let base = AppConfig {
        default_php: Some("8.4".into()),
        ..AppConfig::default()
    };
    let mut after = base.clone();
    after.ports.http = 8080;
    after.ports.mysql = 3307;
    after.ports.dns = 5300;
    after.tlds = vec!["test".into(), "localdev".into()];
    after.default_php = Some("8.3".into());
    assert_eq!(
        kinds(&plan(&base, &after, &facts())),
        vec![
            ConsequenceKind::NginxRerender,
            ConsequenceKind::CertificateReissue,
            ConsequenceKind::MysqlCnfPort,
            ConsequenceKind::MysqlRestartNeeded,
            ConsequenceKind::DnsRestart,
            ConsequenceKind::ResolverRewrite,
            ConsequenceKind::PhpShimRerender,
        ]
    );
}

#[test]
fn a_consequence_serialises_in_the_shape_the_frontend_expects() {
    let json = serde_json::to_value(Consequence {
        kind: ConsequenceKind::ResolverRewrite,
        detail: "test".into(),
        needs_admin: true,
    })
    .unwrap();
    assert_eq!(json["kind"], "resolverRewrite");
    assert_eq!(json["detail"], "test");
    assert_eq!(json["needsAdmin"], true);
}
