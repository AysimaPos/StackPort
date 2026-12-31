use super::*;
use crate::core::config::{ConfigStore, StepState};
use crate::core::errors::ErrorKind;
use crate::core::events::NullSink;
use crate::core::paths::Paths;
use crate::core::state::RuntimeCtx;
use crate::dns::resolver::expected_content;
use crate::dns::service::DnsService;
use crate::installer::manifest::Manifest;
use crate::process::cmd::fake::{fail, ok, FakeRunner};
use crate::services::runtime::ServiceStatus;
use std::sync::Arc;

/// A StackPort root in a temp directory plus a scratch stand-in for `/etc/resolver`: the real
/// one is never read or written by a test.
pub(super) fn ctx() -> (tempfile::TempDir, tempfile::TempDir, InstallCtx) {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let ctx = InstallCtx {
        config: Arc::new(ConfigStore::load_or_default(&paths).unwrap()),
        manifest: Arc::new(Manifest::bundled().unwrap()),
        http: crate::installer::download::http_client().unwrap(),
        paths,
    };
    (tmp, tempfile::tempdir().unwrap(), ctx)
}

/// The service card the view carries through, from the real `DnsService` (no socket is bound
/// by `refresh`) instead of a hand-written `ServiceStatus`.
pub(super) fn card(ctx: &InstallCtx) -> ServiceStatus {
    let rt = Arc::new(RuntimeCtx {
        paths: ctx.paths.clone(),
        config: ctx.config.clone(),
    });
    DnsService::new(rt, Arc::new(NullSink)).refresh()
}

pub(super) fn tlds(ctx: &InstallCtx, list: &[&str]) {
    ctx.config
        .update(|c| c.tlds = list.iter().map(|t| t.to_string()).collect())
        .unwrap();
}

#[test]
fn dns_view_lists_each_tld_with_its_resolver_state() {
    let (_tmp, dir, ctx) = ctx();
    tlds(&ctx, &["test", "localhost", "localdev", "herd"]);
    std::fs::write(dir.path().join("test"), expected_content(35353)).unwrap();
    // A real leftover from another tool: not the two lines StackPort writes, so it stays
    // `Foreign` (our own text at another port is `Stale` — see the test below).
    std::fs::write(dir.path().join("herd"), "nameserver 192.168.64.1\n").unwrap();

    let view = view_blocking(&ctx, dir.path(), card(&ctx));

    assert_eq!(view.port, 35353);
    assert_eq!(view.resolver_dir, dir.path().display().to_string());
    assert_eq!(view.resolver_content, "nameserver 127.0.0.1\nport 35353\n");
    let states: Vec<(&str, &ResolverState)> = view
        .tlds
        .iter()
        .map(|t| (t.tld.as_str(), &t.resolver))
        .collect();
    assert_eq!(states[0].0, "test");
    assert_eq!(states[0].1, &ResolverState::Ok);
    assert_eq!(states[1].1, &ResolverState::Builtin);
    assert_eq!(states[2].1, &ResolverState::Missing);
    assert!(
        matches!(states[3].1, ResolverState::Foreign { content } if content.contains("192.168.64.1")),
        "{:?}",
        states[3].1
    );

    let json = serde_json::to_value(&view).unwrap();
    assert_eq!(json["service"]["id"], "dns");
    assert_eq!(json["port"], 35353);
    assert_eq!(json["resolverDir"], dir.path().display().to_string());
    assert_eq!(
        json["resolverContent"],
        "nameserver 127.0.0.1\nport 35353\n"
    );
    assert_eq!(json["tlds"][0]["tld"], "test");
    assert_eq!(json["tlds"][0]["resolver"]["state"], "ok");
    assert_eq!(json["tlds"][1]["resolver"]["state"], "builtin");
    assert_eq!(json["tlds"][2]["resolver"]["state"], "missing");
    assert_eq!(json["tlds"][3]["resolver"]["state"], "foreign");
    assert!(json["tlds"][3]["resolver"]["content"].is_string());
}

#[test]
fn install_resolvers_prompts_once_for_missing_foreign_and_stale_tlds_and_marks_the_step_done() {
    let (_tmp, dir, ctx) = ctx();
    tlds(&ctx, &["test", "localhost", "localdev", "ours", "old"]);
    std::fs::write(dir.path().join("localdev"), "nameserver 10.0.0.1\n").unwrap();
    std::fs::write(dir.path().join("ours"), expected_content(35353)).unwrap();
    // M3: ours, but written for a DNS port the config no longer uses — it has to be rewritten
    // just like a missing one, in the same single batch.
    std::fs::write(dir.path().join("old"), expected_content(5300)).unwrap();
    let fake = FakeRunner::new(vec![ok("")]);

    install_resolvers_blocking(&ctx, &fake, dir.path()).unwrap();

    let calls = fake.calls();
    assert_eq!(calls.len(), 1, "one password prompt for the whole batch");
    assert_eq!(calls[0].program, "/usr/bin/osascript");
    assert_eq!(
        &calls[0].args[3..],
        ["add", "35353", "test", "localdev", "old"]
    );
    assert_eq!(ctx.config.get().setup.dns, StepState::Done);
}

/// M3: the view hands the new state through untouched, so the page can say "ours, for another
/// port" instead of "another tool wrote this".
#[test]
fn dns_view_reports_our_own_file_at_another_port_as_stale() {
    let (_tmp, dir, ctx) = ctx();
    tlds(&ctx, &["old"]);
    std::fs::write(dir.path().join("old"), expected_content(5300)).unwrap();

    let view = view_blocking(&ctx, dir.path(), card(&ctx));

    assert_eq!(view.tlds[0].resolver, ResolverState::Stale { port: 5300 });
    let json = serde_json::to_value(&view).unwrap();
    assert_eq!(json["tlds"][0]["resolver"]["state"], "stale");
    assert_eq!(json["tlds"][0]["resolver"]["port"], 5300);
}

#[test]
fn install_resolvers_with_nothing_missing_never_prompts() {
    let (_tmp, dir, ctx) = ctx();
    tlds(&ctx, &["test", "localhost"]);
    std::fs::write(dir.path().join("test"), expected_content(35353)).unwrap();
    let fake = FakeRunner::new(vec![]);

    install_resolvers_blocking(&ctx, &fake, dir.path()).unwrap();

    assert!(
        fake.calls().is_empty(),
        "nothing to install, nothing to ask"
    );
    assert_eq!(ctx.config.get().setup.dns, StepState::Done);
}

#[test]
fn a_cancelled_install_changes_nothing() {
    let (_tmp, dir, ctx) = ctx();
    let fake = FakeRunner::new(vec![fail(1, "execution error: User canceled. (-128)")]);

    let err = install_resolvers_blocking(&ctx, &fake, dir.path()).unwrap_err();

    assert_eq!(err.kind, ErrorKind::AdminCancelled);
    assert_eq!(ctx.config.get().setup.dns, StepState::Pending);
    assert!(!dir.path().join("test").exists());
}

#[test]
fn dns_test_rejects_bad_hostnames_before_any_lookup() {
    let (_tmp, _dir, ctx) = ctx();
    let fake = FakeRunner::new(vec![]);

    for bad in ["", "a_b.test", "shop..test", "-x.test", "a/b.test", ".test"] {
        let err = test_blocking(&ctx, &fake, bad).unwrap_err();
        assert_eq!(err.kind, ErrorKind::InvalidInput, "{bad}");
    }
    assert!(
        fake.calls().is_empty(),
        "a name that cannot be looked up never reaches dscacheutil"
    );

    let json = serde_json::to_value(DnsTestResult {
        host: "shop.test".to_string(),
        server_answers: true,
        system_resolves: false,
    })
    .unwrap();
    assert_eq!(json["host"], "shop.test");
    assert_eq!(json["serverAnswers"], true);
    assert_eq!(json["systemResolves"], false);
}
