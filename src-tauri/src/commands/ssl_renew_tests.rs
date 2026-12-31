use super::tests::{ctx, leaf_fingerprint, site, with_sites};
use super::*;
use crate::core::errors::ErrorKind;
use crate::core::events::NullSink;
use crate::core::state::RuntimeCtx;
use crate::process::cmd::{CmdOutput, CommandRunner};
use crate::services::registry::Registry;
use crate::ssl::ca::read_cert_info;
use std::sync::Arc;
use std::time::Duration;

/// Answers every system tool with an empty success. The lock test below runs a whole
/// `renew_site`, whose view step would otherwise reach `AppState`'s default `SystemRunner` and
/// talk to the developer's real keychain and Firefox preferences.
struct Silent;

impl CommandRunner for Silent {
    fn run(
        &self,
        _program: &str,
        _args: &[String],
        _stdin: Option<&[u8]>,
        _timeout: Duration,
    ) -> AppResult<CmdOutput> {
        Ok(CmdOutput {
            code: Some(0),
            stdout: String::new(),
            stderr: String::new(),
        })
    }
}

/// An `AppState` sharing `ctx`'s paths and config, with no `Supervisor` (nothing is running, so
/// nothing is reloaded) and a runner that never touches the real machine.
fn state_for(ctx: &InstallCtx) -> AppState {
    let mut state = AppState::new(
        Arc::new(NullSink),
        ctx.manifest.clone(),
        Arc::new(Registry::default_registry()),
        ctx.http.clone(),
    );
    state.runner = Arc::new(Silent);
    if let Ok(mut slot) = state.runtime.write() {
        *slot = Some(Arc::new(RuntimeCtx {
            paths: ctx.paths.clone(),
            config: ctx.config.clone(),
        }));
    }
    state
}

#[test]
fn renewing_a_site_issues_a_different_certificate() {
    let (_tmp, ctx) = ctx();
    with_sites(&ctx, &[site("shop", "shop.test")]);
    let before = leaf_fingerprint(&ctx, "shop.test");

    renew_site_blocking(&ctx, "shop").unwrap();

    let after = read_cert_info(&ctx.paths.ssl_site_leaf("shop.test")).unwrap();
    assert_ne!(
        after.fingerprint, before,
        "the certificate is really reissued"
    );
    // The same window `ssl::leaf`'s own test uses for a freshly issued 398-day leaf: the
    // remaining days are truncated, and `not_before` is backdated by one.
    assert!(
        (395..=397).contains(&after.days_left),
        "{} days left",
        after.days_left
    );
    assert!(ctx.paths.ssl_site_cert("shop.test").is_file());
    assert!(ctx.paths.ssl_site_key("shop.test").is_file());
}

#[test]
fn renewing_an_unknown_site_is_not_found() {
    let (_tmp, ctx) = ctx();
    with_sites(&ctx, &[site("shop", "shop.test")]);
    let err = renew_site_blocking(&ctx, "ghost").unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotFound);
    assert!(
        ctx.paths.ssl_site_leaf("shop.test").is_file(),
        "the sites that do exist keep their certificates"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn renewing_waits_for_the_sites_lock() {
    let (_tmp, ctx) = ctx();
    with_sites(&ctx, &[site("shop", "shop.test")]);
    let state = state_for(&ctx);
    let before = leaf_fingerprint(&ctx, "shop.test");

    let held = state.sites_ops.lock().await;
    let blocked = tokio::time::timeout(
        Duration::from_millis(250),
        renew_site(&state, "shop".to_string()),
    )
    .await;
    assert!(
        blocked.is_err(),
        "a renewal must wait for whatever mutation holds sites_ops"
    );
    assert_eq!(
        leaf_fingerprint(&ctx, "shop.test"),
        before,
        "and it must not have touched the certificate while it waited"
    );
    drop(held);

    // Free again: the same call now gets through and really reissues. Only the reissue is
    // asserted — the view step afterwards talks to `Silent`, whose answers are not the point.
    let _ = tokio::time::timeout(
        Duration::from_secs(10),
        renew_site(&state, "shop".to_string()),
    )
    .await
    .expect("the renewal proceeds once the lock is free");
    assert_ne!(leaf_fingerprint(&ctx, "shop.test"), before);
}
