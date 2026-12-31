use super::view_tests::ctx;
use super::*;
use crate::core::errors::ErrorKind;
use crate::core::events::NullSink;
use crate::core::state::RuntimeCtx;
use crate::process::cmd::fake::FakeRunner;
use crate::process::cmd::CmdOutput;
use std::sync::Arc;
use std::time::Duration;

/// Answers every system tool with an empty success — `install` runs its privileged script
/// through the runner, so nothing reaches the real `/etc/resolver` or asks for a password.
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

fn state_for(ctx: &InstallCtx) -> AppState {
    let mut state = AppState::new(
        Arc::new(NullSink),
        ctx.manifest.clone(),
        Arc::new(crate::services::registry::Registry::default_registry()),
        ctx.http.clone(),
    );
    state.runner = Arc::new(Silent);
    state.set_runtime(RuntimeCtx {
        paths: ctx.paths.clone(),
        config: ctx.config.clone(),
    });
    state
}

/// Review I1, the DNS door. Adding a suffix re-renders through `configure_all`, which reads
/// `sites.json` and prunes every site-owned file whose id is not in the list it read — so it
/// must not run next to a site mutation.
#[tokio::test(flavor = "multi_thread")]
async fn adding_a_tld_waits_for_the_sites_lock() {
    let (_tmp, _dir, ctx) = ctx();
    // A DNS port nothing else can be listening on: `current_view` refreshes the service card.
    ctx.config
        .update(|c| c.ports.dns = crate::dns::testkit::free_port())
        .unwrap();
    let state = state_for(&ctx);

    let held = state.sites_ops.lock().await;
    let blocked = tokio::time::timeout(
        Duration::from_millis(250),
        add_tld(&state, "localdev".to_string()),
    )
    .await;

    assert!(
        blocked.is_err(),
        "the DNS page must wait for whatever mutation holds sites_ops"
    );
    assert!(
        !ctx.config.get().tlds.contains(&"localdev".to_string()),
        "and it must not have saved the suffix while it waited"
    );
    drop(held);

    tokio::time::timeout(
        Duration::from_secs(10),
        add_tld(&state, "localdev".to_string()),
    )
    .await
    .expect("the door opens once the lock is free")
    .unwrap();
    assert!(ctx.config.get().tlds.contains(&"localdev".to_string()));
}

/// A suffix that is already in the list is not a failure of anything: it gets its own
/// [`ErrorKind::DuplicateTld`], which the DNS page shows as a warning, and the administrator
/// dialog is never opened for it.
#[test]
fn adding_a_tld_that_already_exists_fails_with_duplicate_tld_and_never_asks_for_the_password() {
    let (_tmp, _dir, ctx) = ctx();
    let fake = FakeRunner::new(vec![]);

    let err = add_tld_blocking(&ctx, &fake, "test").unwrap_err();

    assert_eq!(err.kind, ErrorKind::DuplicateTld);
    assert_eq!(err.message, "Bu uzantı zaten ekli");
    assert!(
        fake.calls().is_empty(),
        "a duplicate must never reach osascript"
    );
    assert_eq!(ctx.config.get().tlds, ["test"]);
}
