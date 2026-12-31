use super::tests::ctx;
use super::*;
use crate::core::errors::ErrorKind;
use crate::process::cmd::fake::{fail, ok, FakeCall, FakeRunner};
use crate::process::cmd::CmdOutput;
use crate::ssl::ca::read_cert_info;
use crate::ssl::leaf::{ensure_default, DEFAULT_CERT};
use crate::ssl::testkit::{fingerprint, genuine_ca, listing, look_alike_name};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

/// Answers every `find-certificate` with the listing the keychain would print *at that moment*:
/// the CA that is on disk right now plus a fixed set of other certificates. Scripted output
/// cannot do that — the CA a regeneration creates does not exist when the runner is built — and
/// the freshly generated CA being in the sweep's own listing is exactly what has to be proven
/// harmless. Everything else succeeds silently.
struct LiveKeychain {
    ca_path: PathBuf,
    others: Vec<String>,
    calls: Mutex<Vec<FakeCall>>,
    listings: Mutex<Vec<String>>,
}

impl LiveKeychain {
    fn new(ca_path: PathBuf, others: Vec<String>) -> Self {
        Self {
            ca_path,
            others,
            calls: Mutex::new(Vec::new()),
            listings: Mutex::new(Vec::new()),
        }
    }

    fn calls(&self) -> Vec<FakeCall> {
        self.calls.lock().unwrap().clone()
    }

    fn deleted(&self) -> Vec<String> {
        self.calls()
            .iter()
            .filter(|c| c.args[0] == "delete-certificate")
            .map(|c| c.args[2].clone())
            .collect()
    }

    fn last_listing(&self) -> String {
        self.listings.lock().unwrap().last().cloned().unwrap()
    }
}

impl CommandRunner for LiveKeychain {
    fn run(
        &self,
        program: &str,
        args: &[String],
        stdin: Option<&[u8]>,
        _timeout: Duration,
    ) -> AppResult<CmdOutput> {
        self.calls.lock().unwrap().push(FakeCall {
            program: program.into(),
            args: args.to_vec(),
            stdin: stdin.map(<[u8]>::to_vec),
        });
        if args.first().map(String::as_str) != Some("find-certificate") {
            return ok("");
        }
        let mut pems = Vec::new();
        if let Ok(ca) = std::fs::read_to_string(&self.ca_path) {
            pems.push(ca);
        }
        pems.extend(self.others.iter().cloned());
        let stdout = listing(&pems.iter().map(String::as_str).collect::<Vec<&str>>());
        self.listings.lock().unwrap().push(stdout.clone());
        ok(&stdout)
    }
}

#[test]
fn regenerate_replaces_the_ca_reissues_the_default_certificate_and_aborts_when_the_untrust_dialog_is_cancelled(
) {
    let (_tmp, ctx) = ctx();
    ensure_default(&ctx.paths, &ctx.config.get().tlds).unwrap();
    let before_ca = read_cert_info(&ctx.paths.ssl_ca_cert()).unwrap();
    let before_leaf = read_cert_info(&ctx.paths.ssl_site_leaf(DEFAULT_CERT)).unwrap();

    let before_ca_pem = std::fs::read_to_string(ctx.paths.ssl_ca_cert()).unwrap();
    let cancelling = FakeRunner::new(vec![
        ok(&listing(&[&before_ca_pem])),
        fail(
            1,
            "SecTrustSettingsRemoveTrustSettings: User canceled the operation.",
        ),
    ]);
    let err = regenerate_ca_blocking(&ctx, &cancelling).unwrap_err();

    assert_eq!(err.kind, ErrorKind::Cancelled);
    assert_eq!(
        read_cert_info(&ctx.paths.ssl_ca_cert())
            .unwrap()
            .fingerprint,
        before_ca.fingerprint,
        "the old CA stays in place and trusted"
    );

    let fake = FakeRunner::new(vec![
        ok(""), // untrust(current CA): find-certificate — the keychain has none
        ok(""), // stale-anchor sweep: find-certificate — still none
    ]);
    let reloaded = regenerate_ca_blocking(&ctx, &fake).unwrap();

    assert!(reloaded);
    let after_ca = read_cert_info(&ctx.paths.ssl_ca_cert()).unwrap();
    let after_leaf = read_cert_info(&ctx.paths.ssl_site_leaf(DEFAULT_CERT)).unwrap();
    assert_ne!(after_ca.fingerprint, before_ca.fingerprint);
    assert_ne!(
        after_leaf.fingerprint, before_leaf.fingerprint,
        "the default certificate is re-issued under the new CA"
    );
    assert_eq!(
        fake.calls().len(),
        2,
        "two find-certificate look-ups (untrust the old CA, sweep stale anchors), no dialog for a CA nobody trusts"
    );
    assert!(fake.calls().iter().all(|c| c.args[0] == "find-certificate"));
}

#[test]
fn regenerate_tolerates_an_unparseable_old_ca_and_still_produces_a_new_one() {
    let (_tmp, ctx) = ctx();
    std::fs::create_dir_all(ctx.paths.ssl_ca_dir()).unwrap();
    std::fs::write(ctx.paths.ssl_ca_cert(), "not a certificate").unwrap();
    std::fs::write(ctx.paths.ssl_ca_key(), "not a key").unwrap();

    let fake = FakeRunner::new(vec![ok("")]); // stale-anchor sweep: find-certificate — nothing trusted
    let reloaded = regenerate_ca_blocking(&ctx, &fake).unwrap();

    assert!(reloaded);
    let info = read_cert_info(&ctx.paths.ssl_ca_cert()).unwrap();
    assert!(info.subject.contains("CN=StackPort Local CA"), "{info:?}");
    assert_eq!(
        fake.calls().len(),
        1,
        "an unreadable old CA is skipped, not targeted for untrust"
    );
    assert_eq!(fake.calls()[0].args[0], "find-certificate");
}

/// The sweep sees three things the substring match returns: the CA it has just generated, an
/// older StackPort CA a silent `ensure_ca` left trusted, and a certificate that merely carries
/// the phrase in its name. Only the middle one may be deleted.
#[test]
fn regenerate_untrusts_every_stale_ca_anchor_but_never_the_new_one_or_a_look_alike() {
    let (_tmp, ctx) = ctx();
    ensure_default(&ctx.paths, &ctx.config.get().tlds).unwrap();
    let before_ca_fp = read_cert_info(&ctx.paths.ssl_ca_cert())
        .unwrap()
        .fingerprint;
    let stale = genuine_ca();
    let look_alike = look_alike_name();
    let runner = LiveKeychain::new(
        ctx.paths.ssl_ca_cert(),
        vec![stale.clone(), look_alike.clone()],
    );

    let reloaded = regenerate_ca_blocking(&ctx, &runner).unwrap();
    assert!(reloaded);

    let after_ca_fp = read_cert_info(&ctx.paths.ssl_ca_cert())
        .unwrap()
        .fingerprint;
    assert!(
        runner.last_listing().contains(&after_ca_fp),
        "the freshly generated CA really is in the listing the sweep works from"
    );
    assert_eq!(
        runner.deleted(),
        vec![before_ca_fp, fingerprint(&stale)],
        "the replaced CA and the stale anchor, and nothing else"
    );
    assert!(!runner.deleted().contains(&after_ca_fp));
    assert!(!runner.deleted().contains(&fingerprint(&look_alike)));
}

#[test]
fn untrust_ca_blocking_is_not_found_without_a_ca_on_disk() {
    let (_tmp, ctx) = ctx();
    let fake = FakeRunner::new(vec![]);

    let err = untrust_ca_blocking(&ctx, &fake).unwrap_err();

    assert_eq!(err.kind, ErrorKind::NotFound);
    assert_eq!(
        fake.calls().len(),
        0,
        "no security call is made without a CA on disk"
    );
}

#[test]
fn untrust_ca_blocking_passes_the_current_cas_own_fingerprint_to_keychain_untrust() {
    let (_tmp, ctx) = ctx();
    ensure_default(&ctx.paths, &ctx.config.get().tlds).unwrap();
    let fp = read_cert_info(&ctx.paths.ssl_ca_cert())
        .unwrap()
        .fingerprint;
    // A second, unrelated StackPort CA in the keychain listing makes sure the current CA's own
    // fingerprint — not just any match — is what reaches `delete-certificate`.
    let ca_pem = std::fs::read_to_string(ctx.paths.ssl_ca_cert()).unwrap();
    let fake = FakeRunner::new(vec![ok(&listing(&[&genuine_ca(), &ca_pem])), ok("")]);

    untrust_ca_blocking(&ctx, &fake).unwrap();

    let calls = fake.calls();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].args[0], "find-certificate");
    assert_eq!(calls[1].args[0], "delete-certificate");
    assert_eq!(calls[1].args[2], fp);
}
