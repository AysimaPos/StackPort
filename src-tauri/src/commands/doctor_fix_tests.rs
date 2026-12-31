use super::run_tests::{ids, silent_runner, Fixture};
use super::*;
use crate::doctor::{CheckId, FixId};

#[tokio::test(flavor = "multi_thread")]
async fn the_path_fix_writes_the_block_into_the_given_home() {
    let f = Fixture::new(silent_runner());
    assert!(
        ids(&f.report().await).contains(&CheckId::PathMissing),
        "the block is not there yet"
    );

    let after = f.fix(FixId::EnablePath, None).await.unwrap();

    let zshrc =
        std::fs::read_to_string(f.home.join(".zshrc")).expect("written under the temp HOME");
    assert!(zshrc.contains(crate::shell::path::BEGIN), "{zshrc}");
    assert!(
        !ids(&after).contains(&CheckId::PathMissing),
        "{:?}",
        ids(&after)
    );
    assert!(
        f.state.runtime().unwrap().config.get().path_integration,
        "and the choice is recorded"
    );
}

/// Addendum A8: the finding the user clicked was rendered some time ago, so the facts are
/// re-gathered and the pid is only signalled while it is still an orphan by the doctor's own
/// rule. pid 1 never is — so the click is refused rather than acted on.
#[tokio::test(flavor = "multi_thread")]
async fn the_stop_process_fix_refuses_a_pid_that_is_not_ours() {
    let f = Fixture::new(silent_runner());

    let err = f
        .fix(FixId::StopProcess, Some("1".into()))
        .await
        .unwrap_err();
    assert_eq!(err.kind, crate::core::errors::ErrorKind::Conflict);
    assert!(err.message.contains("yeniden tara"), "{}", err.message);

    let err = f.fix(FixId::StopProcess, None).await.unwrap_err();
    assert_eq!(err.kind, crate::core::errors::ErrorKind::InvalidInput);

    // The rule underneath is unchanged: a live pid that is not ours is still refused there too.
    assert_eq!(
        crate::doctor::fixes::stop_process(&f.paths, 1)
            .unwrap_err()
            .kind,
        crate::core::errors::ErrorKind::PermissionDenied
    );
}

/// Review M3: `home` and `resolver_dir` are both `&Path`, so a swapped call compiles in silence —
/// and the failure is quiet in one direction (`pathMissing` checks the wrong directory) and loud
/// in the other (`EnablePath` writes `.zshrc` into `/etc/resolver`). Both entry points now take
/// them in the same order, and this is the test that would notice if they were ever exchanged:
/// with the block in `home` and the resolver file in `resolver_dir`, **neither** finding appears.
#[tokio::test(flavor = "multi_thread")]
async fn the_home_and_resolver_directories_are_not_interchangeable() {
    let f = Fixture::new(silent_runner());
    std::fs::write(
        f.home.join(".zshrc"),
        format!("{}\n", crate::shell::path::block_body(f.paths.root())),
    )
    .unwrap();
    let port = f.state.runtime().unwrap().config.get().ports.dns;
    std::fs::write(
        f.resolver_dir.join("test"),
        crate::dns::resolver::expected_content(port),
    )
    .unwrap();

    let ids = ids(&f.report().await);

    assert!(
        !ids.contains(&CheckId::PathMissing),
        "the PATH block is in `home`: {ids:?}"
    );
    assert!(
        !ids.contains(&CheckId::ResolverMissing),
        "and the resolver file is in `resolver_dir`: {ids:?}"
    );
}

/// Review I5: `DoctorCtx` parameterised `home`, `resolver_dir` and `system_root`, but three
/// probes escaped it — `port_facts` shelled out to the real `/usr/sbin/lsof` for 80/443/3306,
/// `brew_services` tested `/opt/homebrew/bin/brew` against the real filesystem, and the
/// `read_policy` fallback asked `/Applications/Firefox.app`. All three are read-only and the
/// assertions survived them, which is exactly the trap: `FakeRunner` replays its scripted
/// outputs **positionally**, so the first doctor test to script a real output would silently
/// shift by one on a machine that happens to have Homebrew, and pass or fail by accident.
#[tokio::test(flavor = "multi_thread")]
async fn the_doctor_only_ever_looks_at_the_machine_it_was_handed() {
    let f = Fixture::new(silent_runner());
    let seed = DoctorSeed::of(
        &f.state,
        f.resolver_dir.clone(),
        f.home.clone(),
        f.system_root.clone(),
    )
    .unwrap();
    let inputs = seed.gather();
    let ctx = inputs.ctx();

    // Every location is under this fixture's temp tree, and none of them exists.
    for brew in ctx.brew {
        assert!(brew.starts_with(&f.system_root), "{}", brew.display());
        assert!(!brew.exists(), "{}", brew.display());
    }
    assert!(ctx.firefox_app.starts_with(&f.system_root));
    assert!(!ctx.firefox_app.exists());

    let facts = crate::doctor::gather(&ctx);

    assert!(
        !facts.firefox_installed,
        "the Firefox probe has to be a field, not a read of this Mac's /Applications"
    );
    assert!(
        facts.leftovers.iter().all(|l| l.tool != "Homebrew"),
        "{:?}",
        facts.leftovers
    );
    let programs: Vec<String> = f
        .runner
        .calls()
        .into_iter()
        .map(|call| call.program)
        .collect();
    assert!(
        !programs.iter().any(|p| p.ends_with("/brew")),
        "the real Homebrew must never be asked: {programs:?}"
    );
    let ports: Vec<u16> = facts.ports.iter().map(|p| p.port).collect();
    assert!(
        ports.iter().all(|p| *p >= 34_000),
        "the doctor inspected a well-known port: {ports:?}"
    );
}
