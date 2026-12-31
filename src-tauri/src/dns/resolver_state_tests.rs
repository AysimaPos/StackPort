use super::*;
use crate::core::errors::ErrorKind;
use crate::process::cmd::fake::{fail, ok, FakeRunner};

pub(super) fn root() -> (tempfile::TempDir, Paths) {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    (tmp, paths)
}

#[test]
fn tld_and_hostname_validation() {
    for good in ["test", "localdev", "a", "x-1", "localhost"] {
        assert!(valid_tld(good), "{good}");
    }
    for bad in [
        "",
        "local",
        "Test",
        "-x",
        "x-",
        "a.b",
        "a/b",
        "../etc",
        "x y",
        &"a".repeat(64),
    ] {
        assert!(!valid_tld(bad), "{bad}");
    }
    for good in [
        "acmestore.test",
        "a.b.c.test",
        "phpmyadmin.localhost",
        "test",
    ] {
        assert!(valid_hostname(good), "{good}");
    }
    for bad in [
        "", ".test", "a..test", "a_b.test", "A.test", "a.test.", "-a.test", "a/b.test",
    ] {
        assert!(!valid_hostname(bad), "{bad}");
    }
}

#[test]
fn resolver_state_tells_ours_from_missing_foreign_and_builtin() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        resolver_state(dir.path(), "test", 35353),
        ResolverState::Missing
    );
    std::fs::write(dir.path().join("test"), expected_content(35353)).unwrap();
    assert_eq!(resolver_state(dir.path(), "test", 35353), ResolverState::Ok);
    assert_eq!(
        resolver_state(dir.path(), "test", 5300),
        ResolverState::Stale { port: 35353 },
        "our own file at another port is stale, not foreign"
    );
    std::fs::write(dir.path().join("dev"), "nameserver 127.0.0.1\n").unwrap();
    assert_eq!(
        resolver_state(dir.path(), "dev", 35353),
        ResolverState::Foreign {
            content: "nameserver 127.0.0.1\n".into()
        }
    );
    assert_eq!(
        resolver_state(dir.path(), "localhost", 35353),
        ResolverState::Builtin
    );
    assert_eq!(
        expected_content(35353),
        "nameserver 127.0.0.1\nport 35353\n"
    );
    assert_eq!(
        serde_json::to_string(&ResolverState::Ok).unwrap(),
        r#"{"state":"ok"}"#
    );
    assert_eq!(
        serde_json::to_string(&ResolverState::Stale { port: 5300 }).unwrap(),
        r#"{"state":"stale","port":5300}"#
    );
}

/// M3: only a byte-for-byte copy of what StackPort writes, for some other port, is
/// `Stale`. Anything else — an extra line, a padded port number, a nonsense port, another
/// tool's file — stays `Foreign`, because the script's `remove` compares exact content and
/// would refuse to delete it anyway.
#[test]
fn only_our_own_two_lines_at_another_port_are_stale() {
    let dir = tempfile::tempdir().unwrap();
    let state = |content: &str| {
        std::fs::write(dir.path().join("test"), content).unwrap();
        resolver_state(dir.path(), "test", 35353)
    };
    assert_eq!(
        state(&expected_content(5300)),
        ResolverState::Stale { port: 5300 }
    );
    assert_eq!(
        state(&expected_content(1)),
        ResolverState::Stale { port: 1 }
    );
    assert_eq!(
        state(&expected_content(65535)),
        ResolverState::Stale { port: 65535 }
    );
    for foreign in [
        "nameserver 127.0.0.1\nport 05300\n",
        "nameserver 127.0.0.1\nport 0\n",
        "nameserver 127.0.0.1\nport 70000\n",
        "nameserver 127.0.0.1\nport 5300\n# herd\n",
        "nameserver 127.0.0.1\nport 5300",
        "nameserver 127.0.0.2\nport 5300\n",
        "nameserver 127.0.0.1\nport \n",
    ] {
        assert!(
            matches!(state(foreign), ResolverState::Foreign { .. }),
            "{foreign:?} should not be stale"
        );
    }
    assert_eq!(state(&expected_content(35353)), ResolverState::Ok);
}

/// Review fix round 1 / minor (b): any read failure other than "missing" (unreadable,
/// not UTF-8) must be shown to the user as something present, not silently treated as
/// empty — otherwise an install would overwrite it without anyone having seen it.
#[test]
fn resolver_state_surfaces_an_unreadable_file_as_foreign_instead_of_missing() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("test"), [0xFF, 0xFE, 0x00, 0xFF]).unwrap();
    match resolver_state(dir.path(), "test", 35353) {
        ResolverState::Foreign { content } => {
            assert!(content.contains("okunamadı"), "{content}");
        }
        other => panic!("expected Foreign, got {other:?}"),
    }
}

/// Review fix round 1 / minor (e), tightened by the final review: pins the directory the
/// script *assigns* against the Rust constant — the old `contains(RESOLVER_DIR)` was
/// satisfied by a comment mentioning the path.
#[test]
fn resolver_script_default_dir_matches_the_rust_constant() {
    assert!(
        RESOLVER_SCRIPT.contains(&format!("\nRESOLVER_DIR={RESOLVER_DIR}\n")),
        "the script must assign the same directory the Rust side names"
    );
}

#[test]
fn system_resolves_reads_dscacheutil() {
    let fake = FakeRunner::new(vec![
        ok("name: shop.test\nip_address: 127.0.0.1\n\n"),
        ok(""),
        ok("name: x\nip_address: 93.184.216.34\n"),
    ]);
    assert!(system_resolves(&fake, "shop.test").unwrap());
    assert!(!system_resolves(&fake, "shop.test").unwrap());
    assert!(!system_resolves(&fake, "shop.test").unwrap());
    let call = &fake.calls()[0];
    assert_eq!(call.program, "/usr/bin/dscacheutil");
    assert_eq!(call.args, ["-q", "host", "-a", "name", "shop.test"]);
    assert_eq!(
        system_resolves(&fake, "bad host").unwrap_err().kind,
        ErrorKind::InvalidInput
    );
}

/// Review fix round 1 / minor (d): a `dscacheutil` that exits non-zero must not be silently
/// read as "doesn't resolve" — that's a real failure, distinct from a clean "no such host".
#[test]
fn system_resolves_reports_a_failing_dscacheutil_as_process_failed() {
    let fake = FakeRunner::new(vec![fail(1, "dscacheutil: some error")]);
    let err = system_resolves(&fake, "shop.test").unwrap_err();
    assert_eq!(err.kind, ErrorKind::ProcessFailed);
    assert!(err.details.unwrap().contains("some error"));
}

/// Review fix round 1, M8: Rust and the script have to agree about a file that is ours plus a
/// stray newline. `remove` compares bytes and calls it foreign, so `resolver_state` must not
/// call it `Stale` — a `Stale` file is one StackPort rewrites *and removes*, and the script
/// would leave this one behind.
#[test]
fn a_file_with_a_stray_trailing_newline_is_foreign_like_the_script_says() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("test"),
        format!("{}\n", expected_content(35353)),
    )
    .unwrap();
    assert!(
        matches!(
            resolver_state(dir.path(), "test", 35353),
            ResolverState::Foreign { .. }
        ),
        "{:?}",
        resolver_state(dir.path(), "test", 35353)
    );
    // …and at another port, where `Stale` would otherwise be the tempting answer.
    assert!(matches!(
        resolver_state(dir.path(), "test", 5300),
        ResolverState::Foreign { .. }
    ));
}
