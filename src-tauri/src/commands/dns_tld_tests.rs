use super::view_tests::{ctx, tlds};
use super::*;
use crate::core::config::ConfigStore;
use crate::core::errors::ErrorKind;
use crate::dns::resolver::expected_content;
use crate::process::cmd::fake::{fail, ok, FakeRunner};
use crate::process::cmd::CmdOutput;
use std::sync::Arc;
use std::time::Duration;

/// A second caller that finishes first: it saves the same TLD while this call's password dialog
/// is still open, which is the only way the in-lock re-check inside `add_tld_blocking` fires.
struct RacingCaller {
    config: Arc<ConfigStore>,
    tld: String,
}

impl CommandRunner for RacingCaller {
    fn run(
        &self,
        _program: &str,
        _args: &[String],
        _stdin: Option<&[u8]>,
        _timeout: Duration,
    ) -> AppResult<CmdOutput> {
        self.config
            .update(|c| c.tlds.push(self.tld.clone()))
            .unwrap();
        ok("")
    }
}

/// T8 review 2/7c: the resolver file is written before the TLD is persisted, so a store that
/// cannot save leaves a file behind that nothing in the configuration accounts for. The error
/// has to say so — in the log with the path, and to the user with a way out.
#[test]
fn add_tld_reports_the_orphaned_resolver_file_when_persisting_fails() {
    use std::os::unix::fs::PermissionsExt;
    let (tmp, _dir, ctx) = ctx();
    let config_dir = ctx.paths.config();
    let original = std::fs::metadata(&config_dir).unwrap().permissions().mode() & 0o777;
    std::fs::set_permissions(&config_dir, std::fs::Permissions::from_mode(0o555)).unwrap();
    let fake = FakeRunner::new(vec![ok("")]);

    let err = add_tld_blocking(&ctx, &fake, "localdev").unwrap_err();

    std::fs::set_permissions(&config_dir, std::fs::Permissions::from_mode(original)).unwrap();
    assert_eq!(
        fake.calls().len(),
        1,
        "the resolver file was written before the store was asked to save"
    );
    assert_eq!(
        err.hint.as_deref(),
        Some(
            "Çözümleyici dosyası yazıldı ama ayar kaydedilemedi; uzantıyı yeniden ekleyip kaldırarak temizleyebilirsin"
        )
    );
    assert!(!ctx.config.get().tlds.contains(&"localdev".to_string()));
    drop(tmp);
}

/// The same failure for `localhost` writes no file at all (macOS resolves `*.localhost`
/// itself), so the user must not be told to go and clean one up.
#[test]
fn a_failed_save_for_localhost_carries_no_orphan_hint() {
    use std::os::unix::fs::PermissionsExt;
    let (tmp, _dir, ctx) = ctx();
    let config_dir = ctx.paths.config();
    let original = std::fs::metadata(&config_dir).unwrap().permissions().mode() & 0o777;
    std::fs::set_permissions(&config_dir, std::fs::Permissions::from_mode(0o555)).unwrap();
    let fake = FakeRunner::new(vec![]);

    let err = add_tld_blocking(&ctx, &fake, "localhost").unwrap_err();

    std::fs::set_permissions(&config_dir, std::fs::Permissions::from_mode(original)).unwrap();
    assert!(fake.calls().is_empty(), "no resolver file, no prompt");
    assert_ne!(
        err.hint.as_deref(),
        Some(
            "Çözümleyici dosyası yazıldı ama ayar kaydedilemedi; uzantıyı yeniden ekleyip kaldırarak temizleyebilirsin"
        )
    );
    drop(tmp);
}

/// The in-lock re-check is not an orphan: a racing call saved the TLD, so the resolver file
/// this call wrote is exactly the one that TLD needs and the configuration accounts for it.
/// Telling the user to go and clean up an orphan that does not exist would be wrong.
#[test]
fn the_duplicate_race_is_reported_without_the_orphan_hint() {
    let (_tmp, _dir, ctx) = ctx();
    let racing = RacingCaller {
        config: ctx.config.clone(),
        tld: "localdev".to_string(),
    };

    let err = add_tld_blocking(&ctx, &racing, "localdev").unwrap_err();

    assert_eq!(err.kind, ErrorKind::DuplicateTld);
    assert_eq!(err.message, "Bu uzantı zaten ekli");
    assert_eq!(
        err.hint, None,
        "the TLD is saved and its resolver file is accounted for"
    );
    assert_eq!(ctx.config.get().tlds, ["test", "localdev"]);
}

#[test]
fn add_tld_normalises_validates_and_persists_only_after_the_admin_step() {
    let (_tmp, _dir, ctx) = ctx();
    let cancelling = FakeRunner::new(vec![fail(1, "execution error: User canceled. (-128)")]);

    let err = add_tld_blocking(&ctx, &cancelling, " .LocalDev ").unwrap_err();

    assert_eq!(err.kind, ErrorKind::AdminCancelled);
    assert_eq!(
        ctx.config.get().tlds,
        ["test"],
        "a cancelled prompt leaves the config untouched"
    );

    let fake = FakeRunner::new(vec![ok("")]);
    add_tld_blocking(&ctx, &fake, " .LocalDev ").unwrap();

    assert_eq!(ctx.config.get().tlds, ["test", "localdev"]);
    assert_eq!(&fake.calls()[0].args[3..], ["add", "35353", "localdev"]);
}

#[test]
fn add_tld_rejects_duplicates_and_local() {
    let (_tmp, _dir, ctx) = ctx();
    let fake = FakeRunner::new(vec![]);

    let err = add_tld_blocking(&ctx, &fake, "local").unwrap_err();
    assert_eq!(err.kind, ErrorKind::InvalidInput);
    assert_eq!(
        err.hint.as_deref(),
        Some("Küçük harf, rakam ve tire kullan; 'local' mDNS için ayrılmıştır")
    );
    for bad in ["", "a b", "../etc", "a.b", &"a".repeat(64)] {
        assert_eq!(
            add_tld_blocking(&ctx, &fake, bad).unwrap_err().kind,
            ErrorKind::InvalidInput,
            "{bad}"
        );
    }

    let err = add_tld_blocking(&ctx, &fake, " TEST ").unwrap_err();
    assert_eq!(err.kind, ErrorKind::DuplicateTld);
    assert_eq!(err.message, "Bu uzantı zaten ekli");

    assert!(fake.calls().is_empty(), "nothing valid reached osascript");
    assert_eq!(ctx.config.get().tlds, ["test"]);
}

#[test]
fn adding_localhost_needs_no_admin_prompt() {
    let (_tmp, _dir, ctx) = ctx();
    let fake = FakeRunner::new(vec![]);

    add_tld_blocking(&ctx, &fake, "localhost").unwrap();

    assert!(
        fake.calls().is_empty(),
        "macOS resolves *.localhost without a resolver file"
    );
    assert_eq!(ctx.config.get().tlds, ["test", "localhost"]);
}

#[test]
fn remove_tld_uninstalls_only_our_own_file() {
    let (_tmp, dir, ctx) = ctx();
    tlds(&ctx, &["test", "herd"]);
    std::fs::write(dir.path().join("test"), expected_content(35353)).unwrap();
    std::fs::write(dir.path().join("herd"), "nameserver 10.0.0.1\n").unwrap();

    let fake = FakeRunner::new(vec![ok("")]);
    remove_tld_blocking(&ctx, &fake, dir.path(), "test").unwrap();

    assert_eq!(fake.calls().len(), 1);
    assert_eq!(&fake.calls()[0].args[3..], ["remove", "35353", "test"]);
    assert_eq!(ctx.config.get().tlds, ["herd"]);

    let foreign = FakeRunner::new(vec![]);
    remove_tld_blocking(&ctx, &foreign, dir.path(), "herd").unwrap();

    assert!(
        foreign.calls().is_empty(),
        "a file StackPort did not write is never removed"
    );
    assert!(dir.path().join("herd").exists());
    assert!(ctx.config.get().tlds.is_empty());
}

#[test]
fn remove_tld_of_an_unknown_suffix_is_not_found() {
    let (_tmp, dir, ctx) = ctx();
    let fake = FakeRunner::new(vec![]);

    let err = remove_tld_blocking(&ctx, &fake, dir.path(), "nope").unwrap_err();

    assert_eq!(err.kind, ErrorKind::NotFound);
    assert_eq!(err.message, "Uzantı bulunamadı: nope");
    assert!(fake.calls().is_empty());
    assert_eq!(ctx.config.get().tlds, ["test"]);
}

#[test]
fn removing_a_tld_a_site_uses_is_a_conflict_and_never_prompts() {
    let (_tmp, dir, ctx) = ctx();
    tlds(&ctx, &["test", "localdev"]);
    std::fs::write(dir.path().join("test"), expected_content(35353)).unwrap();
    crate::sites::store::save(
        &ctx.paths,
        &[crate::sites::model::Site {
            id: "shop".into(),
            name: "Shop".into(),
            domain: "shop.test".into(),
            aliases: Vec::new(),
            path: "/projects/shop".into(),
            public_path: "public".into(),
            kind: crate::sites::model::SiteKind::Laravel,
            php: Some("8.4".into()),
            ssl: true,
            force_https: true,
            max_body_size: "256m".into(),
            created_at: "2026-09-17T10:00:00+03:00".into(),
        }],
    )
    .unwrap();
    let fake = FakeRunner::new(Vec::new());

    let err = remove_tld_blocking(&ctx, &fake, dir.path(), "test").unwrap_err();

    assert_eq!(err.kind, ErrorKind::Conflict);
    assert!(err.message.contains("shop.test"), "{}", err.message);
    assert!(err.hint.is_some());
    assert!(
        fake.calls().is_empty(),
        "the guard runs before the admin prompt: {:?}",
        fake.calls()
    );
    assert!(ctx.config.get().tlds.contains(&"test".to_string()));
    assert!(
        dir.path().join("test").exists(),
        "the resolver file is left exactly as it was"
    );
}

/// Re-homed from `commands/settings_tests.rs` in Task 8's fix round 1: the settings door can no
/// longer see a `tlds` patch at all, so the rule now only has one place left to fire. The same
/// reasoning `guard_tld_removal` follows for a list it cannot read — we cannot prove nothing uses
/// the suffix, so the removal is refused with `sites.json`'s own `ConfigInvalid` rather than being
/// waved through, and the administrator dialog is never opened.
#[test]
fn an_unreadable_sites_json_stops_a_tld_removal_before_the_password_prompt() {
    let (_tmp, dir, ctx) = ctx();
    tlds(&ctx, &["test", "localdev"]);
    std::fs::write(dir.path().join("test"), expected_content(35353)).unwrap();
    std::fs::write(ctx.paths.sites_file(), "{ not json").unwrap();
    let fake = FakeRunner::new(Vec::new());

    let err = remove_tld_blocking(&ctx, &fake, dir.path(), "test").unwrap_err();

    assert_eq!(err.kind, ErrorKind::ConfigInvalid);
    assert!(
        fake.calls().is_empty(),
        "nothing privileged runs for a removal we cannot judge: {:?}",
        fake.calls()
    );
    assert_eq!(ctx.config.get().tlds, ["test", "localdev"]);
    assert!(
        dir.path().join("test").exists(),
        "the resolver file is left exactly as it was"
    );
}

#[test]
fn removing_a_tld_no_site_uses_is_not_blocked() {
    let (_tmp, dir, ctx) = ctx();
    tlds(&ctx, &["test", "localdev"]);
    crate::sites::store::save(&ctx.paths, &[]).unwrap();
    let fake = FakeRunner::new(vec![ok("")]);

    remove_tld_blocking(&ctx, &fake, dir.path(), "localdev").unwrap();

    assert!(!ctx.config.get().tlds.contains(&"localdev".to_string()));
}
