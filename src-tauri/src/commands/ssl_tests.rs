use super::*;
use crate::core::config::{ConfigStore, StepState};
use crate::core::errors::ErrorKind;
use crate::core::paths::Paths;
use crate::installer::manifest::Manifest;
use crate::process::cmd::fake::{fail, ok, FakeRunner};
use crate::ssl::leaf::DEFAULT_CERT;
use std::sync::Arc;

pub(super) fn ctx() -> (tempfile::TempDir, InstallCtx) {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let ctx = InstallCtx {
        config: Arc::new(ConfigStore::load_or_default(&paths).unwrap()),
        manifest: Arc::new(Manifest::bundled().unwrap()),
        http: crate::installer::download::http_client().unwrap(),
        paths,
    };
    (tmp, ctx)
}

pub(super) fn ca_path(ctx: &InstallCtx) -> String {
    ctx.paths.ssl_ca_cert().display().to_string()
}

/// The two reads `firefox::read_policy` makes on a Mac that has never seen the policy: the
/// domain has no `EnterprisePoliciesEnabled` and `plutil` finds no `Certificates` key.
fn firefox_reads_nothing() -> Vec<crate::core::errors::AppResult<crate::process::cmd::CmdOutput>> {
    vec![
        fail(1, "does not exist"),
        ok("<plist><dict></dict></plist>"),
        fail(1, "No value at that key path"),
    ]
}

#[test]
fn ssl_status_without_a_ca_is_all_empty_and_never_runs_security() {
    let (_tmp, ctx) = ctx();
    let fake = FakeRunner::new(firefox_reads_nothing());

    let view = view_blocking(&ctx, &fake).unwrap();

    assert!(view.ca.is_none() && view.default_cert.is_none());
    assert!(!view.trusted, "nothing to trust yet");
    assert!(!view.https_active, "no certificate, no HTTPS listener");
    assert_eq!(view.https_port, 443);
    assert_eq!(view.ca_path, ca_path(&ctx));
    assert!(!view.firefox.enterprise_enabled && !view.firefox.ca_installed);
    let programs: Vec<String> = fake.calls().into_iter().map(|c| c.program).collect();
    assert!(
        programs.iter().all(|p| p != "/usr/bin/security"),
        "the keychain is not consulted without a CA: {programs:?}"
    );

    let json = serde_json::to_value(&view).unwrap();
    assert!(json["ca"].is_null() && json["defaultCert"].is_null());
    assert_eq!(json["caPath"], ca_path(&ctx));
    assert_eq!(json["trusted"], false);
    assert_eq!(json["httpsPort"], 443);
    assert_eq!(json["httpsActive"], false);
    assert_eq!(json["firefox"]["enterpriseEnabled"], false);
    assert_eq!(json["firefox"]["caInstalled"], false);
    assert!(json["firefox"]["installed"].is_boolean());
}

#[test]
fn trust_creates_the_ca_and_default_certificate_then_asks_the_keychain_and_marks_the_setup_step_done(
) {
    let (_tmp, ctx) = ctx();
    let fake = FakeRunner::new(vec![ok("")]);

    let reloaded = trust_ca_blocking(&ctx, &fake).unwrap();

    assert!(reloaded, "a fresh CA and certificate need a nginx reload");
    assert!(ctx.paths.ssl_ca_cert().is_file());
    assert!(ctx.paths.ssl_site_cert(DEFAULT_CERT).is_file());
    assert!(ctx.paths.ssl_site_key(DEFAULT_CERT).is_file());
    let calls = fake.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].program, "/usr/bin/security");
    assert_eq!(calls[0].args[0], "add-trusted-cert");
    assert_eq!(calls[0].args.last(), Some(&ca_path(&ctx)));
    assert_eq!(ctx.config.get().setup.ssl, StepState::Done);
}

#[test]
fn a_cancelled_keychain_dialog_keeps_the_ca_and_reports_cancelled() {
    let (_tmp, ctx) = ctx();
    let fake = FakeRunner::new(vec![fail(
        1,
        "SecTrustSettingsSetTrustSettings: User canceled the operation.",
    )]);

    let err = trust_ca_blocking(&ctx, &fake).unwrap_err();

    assert_eq!(err.kind, ErrorKind::Cancelled);
    assert!(
        ctx.paths.ssl_ca_cert().is_file(),
        "the CA stays on disk, untrusted"
    );
    assert_eq!(ctx.config.get().setup.ssl, StepState::Pending);
}

#[test]
fn firefox_apply_remembers_that_it_enabled_enterprise_policies_and_remove_turns_it_off_again() {
    let (_tmp, ctx) = ctx();
    let apply = FakeRunner::new(vec![
        fail(1, "does not exist"),            // read EnterprisePoliciesEnabled: off
        ok("<plist><dict></dict></plist>"),   // defaults export
        fail(1, "No value at that key path"), // plutil: no Certificates key
        ok(""), // defaults write Certificates -dict-add Install (FIRST write)
        ok(""), // defaults write EnterprisePoliciesEnabled -bool TRUE (SECOND write)
    ]);

    apply_firefox_policy_blocking(&ctx, &apply).unwrap();

    assert!(ctx.config.get().ssl.firefox_enterprise_enabled_by_us);
    let install = apply
        .calls()
        .into_iter()
        .find(|c| {
            c.args.first().map(String::as_str) == Some("write")
                && c.args.contains(&"Certificates".to_string())
        })
        .expect("the CA is added to Certificates.Install");
    assert!(install.args.last().unwrap().contains(&ca_path(&ctx)));

    let remove = FakeRunner::new(vec![
        ok("<plist><dict></dict></plist>"),
        ok(&format!("{{\"Install\":[\"{}\"]}}", ca_path(&ctx))),
        ok(""), // defaults delete Certificates
        ok(""), // defaults delete EnterprisePoliciesEnabled
    ]);

    remove_firefox_policy_blocking(&ctx, &remove).unwrap();

    assert!(!ctx.config.get().ssl.firefox_enterprise_enabled_by_us);
    let last = remove.calls().last().cloned().expect("a last call");
    assert_eq!(
        last.args,
        ["delete", "org.mozilla.firefox", "EnterprisePoliciesEnabled"]
    );
}

#[test]
fn firefox_remove_leaves_the_flag_the_user_had_set() {
    let (_tmp, ctx) = ctx();
    assert!(
        !ctx.config.get().ssl.firefox_enterprise_enabled_by_us,
        "StackPort never switched it on, so the user did"
    );
    let remove = FakeRunner::new(vec![
        ok("<plist><dict></dict></plist>"),
        ok(&format!("{{\"Install\":[\"{}\"]}}", ca_path(&ctx))),
        ok(""), // defaults delete Certificates
    ]);

    remove_firefox_policy_blocking(&ctx, &remove).unwrap();

    assert_eq!(remove.calls().len(), 3);
    assert!(
        !remove
            .calls()
            .iter()
            .any(|c| c.args.contains(&"EnterprisePoliciesEnabled".to_string())),
        "a policy switch the user owns is left alone"
    );
    assert!(!ctx.config.get().ssl.firefox_enterprise_enabled_by_us);
}

#[test]
fn apply_firefox_policy_leaves_the_flag_untouched_when_policies_were_already_on() {
    let (_tmp, ctx) = ctx();
    let fake = FakeRunner::new(vec![
        ok("1\n"),                  // EnterprisePoliciesEnabled already on
        ok("exported-plist-bytes"), // defaults export
        ok(&format!("{{\"Install\":[\"{}\"]}}", ca_path(&ctx))), // CA already installed
    ]);

    apply_firefox_policy_blocking(&ctx, &fake).unwrap();

    assert!(
        !ctx.config.get().ssl.firefox_enterprise_enabled_by_us,
        "apply_policy reported false (nothing newly enabled); the flag must stay untouched"
    );
    assert_eq!(
        fake.calls().len(),
        3,
        "already on and already installed: no write calls at all"
    );
}
