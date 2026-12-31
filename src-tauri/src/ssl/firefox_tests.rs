use super::*;
use crate::process::cmd::fake::{fail, ok, FakeRunner};
use std::path::Path;

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

#[test]
fn reads_the_install_list_through_defaults_export_and_plutil_extract() {
    let fake = FakeRunner::new(vec![
        fail(1, "missing key"),
        ok("exported-plist-bytes"),
        ok(r#"{"Install":["/a/ca.pem","/b/ca.pem"]}"#),
    ]);
    let policy = read_policy(&fake, Path::new("/a/ca.pem"), false).unwrap();
    assert!(policy.ca_installed);
    assert!(!policy.enterprise_enabled);

    let calls = fake.calls();
    assert_eq!(calls.len(), 3);
    assert_eq!(calls[0].program, "/usr/bin/defaults");
    assert_eq!(
        calls[0].args,
        args(&["read", FIREFOX_DOMAIN, "EnterprisePoliciesEnabled"])
    );
    assert_eq!(calls[1].program, "/usr/bin/defaults");
    assert_eq!(calls[1].args, args(&["export", FIREFOX_DOMAIN, "-"]));
    assert_eq!(calls[2].program, "/usr/bin/plutil");
    assert_eq!(
        calls[2].args,
        args(&["-extract", "Certificates", "json", "-o", "-", "-"])
    );
    assert_eq!(
        calls[2].stdin.as_deref(),
        Some(b"exported-plist-bytes".as_slice())
    );
}

#[test]
fn a_missing_domain_or_key_reads_as_nothing_installed() {
    let fake = FakeRunner::new(vec![
        fail(1, "missing key"),
        ok("exported-plist-bytes"),
        fail(
            1,
            "No value at that key path or invalid key path: Certificates",
        ),
    ]);
    let policy = read_policy(&fake, Path::new("/a/ca.pem"), false).unwrap();
    assert!(!policy.enterprise_enabled);
    assert!(!policy.ca_installed);
}

#[test]
fn apply_enables_policies_appends_our_ca_and_keeps_foreign_entries() {
    let fake = FakeRunner::new(vec![
        fail(1, "missing key"),
        ok("exported-plist-bytes"),
        ok(r#"{"Install":["/other/ca.pem"],"ImportEnterpriseRoots":true}"#),
        ok(""),
        ok(""),
    ]);
    let ca = Path::new("/r/ssl/ca/stackport-ca.pem");
    assert!(apply_policy(&fake, ca).unwrap());

    let calls = fake.calls();
    assert_eq!(calls.len(), 5);
    // The Install list is written FIRST and EnterprisePoliciesEnabled SECOND, so a failure
    // between the two never leaves "policies enabled, CA not installed".
    assert_eq!(
        calls[3].args,
        args(&[
            "write",
            FIREFOX_DOMAIN,
            "Certificates",
            "-dict-add",
            "Install",
            "( \"/other/ca.pem\", \"/r/ssl/ca/stackport-ca.pem\" )",
        ])
    );
    assert_eq!(
        calls[4].args,
        args(&[
            "write",
            FIREFOX_DOMAIN,
            "EnterprisePoliciesEnabled",
            "-bool",
            "TRUE"
        ])
    );
}

#[test]
fn apply_is_idempotent_and_reports_false_when_policies_were_already_on() {
    let fake = FakeRunner::new(vec![
        ok("1\n"),
        ok("exported-plist-bytes"),
        ok(r#"{"Install":["/r/ssl/ca/stackport-ca.pem"]}"#),
    ]);
    let ca = Path::new("/r/ssl/ca/stackport-ca.pem");
    assert!(!apply_policy(&fake, ca).unwrap());
    assert_eq!(fake.calls().len(), 3);
}

#[test]
fn remove_deletes_the_key_when_ours_was_the_only_content() {
    let fake = FakeRunner::new(vec![
        ok("exported-plist-bytes"),
        ok(r#"{"Install":["/r/ssl/ca/stackport-ca.pem"]}"#),
        ok(""),
    ]);
    let ca = Path::new("/r/ssl/ca/stackport-ca.pem");
    assert!(remove_policy(&fake, ca, false).unwrap());
    let calls = fake.calls();
    assert_eq!(calls.len(), 3);
    assert_eq!(
        calls[2].args,
        args(&["delete", FIREFOX_DOMAIN, "Certificates"])
    );
}

#[test]
fn remove_writes_an_empty_list_instead_of_deleting_when_a_sibling_key_remains() {
    let fake = FakeRunner::new(vec![
        ok("exported-plist-bytes"),
        ok(r#"{"Install":["/r/ssl/ca/stackport-ca.pem"],"ImportEnterpriseRoots":true}"#),
        ok(""),
    ]);
    let ca = Path::new("/r/ssl/ca/stackport-ca.pem");
    assert!(remove_policy(&fake, ca, false).unwrap());
    let calls = fake.calls();
    assert_eq!(calls.len(), 3);
    assert_eq!(
        calls[2].args,
        args(&[
            "write",
            FIREFOX_DOMAIN,
            "Certificates",
            "-dict-add",
            "Install",
            "( )"
        ])
    );
}

#[test]
fn remove_keeps_foreign_entries_and_sibling_keys() {
    let fake = FakeRunner::new(vec![
        ok("exported-plist-bytes"),
        ok(
            r#"{"Install":["/other/ca.pem","/r/ssl/ca/stackport-ca.pem"],"ImportEnterpriseRoots":true}"#,
        ),
        ok(""),
    ]);
    let ca = Path::new("/r/ssl/ca/stackport-ca.pem");
    assert!(remove_policy(&fake, ca, false).unwrap());
    let calls = fake.calls();
    assert_eq!(calls.len(), 3);
    assert_eq!(
        calls[2].args,
        args(&[
            "write",
            FIREFOX_DOMAIN,
            "Certificates",
            "-dict-add",
            "Install",
            "( \"/other/ca.pem\" )",
        ])
    );
}

#[test]
fn remove_with_disable_enterprise_deletes_the_flag() {
    let fake = FakeRunner::new(vec![
        ok("exported-plist-bytes"),
        ok(r#"{"Install":[]}"#),
        ok(""),
    ]);
    let ca = Path::new("/r/ssl/ca/stackport-ca.pem");
    assert!(remove_policy(&fake, ca, true).unwrap());
    let calls = fake.calls();
    assert_eq!(calls.len(), 3);
    assert_eq!(
        calls[2].args,
        args(&["delete", FIREFOX_DOMAIN, "EnterprisePoliciesEnabled"])
    );
}

#[test]
fn remove_writes_nothing_when_nothing_of_ours_was_present() {
    let fake = FakeRunner::new(vec![
        ok("exported-plist-bytes"),
        ok(r#"{"Install":["/other/ca.pem"]}"#),
    ]);
    let ca = Path::new("/r/ssl/ca/stackport-ca.pem");
    assert!(
        !remove_policy(&fake, ca, false).unwrap(),
        "nothing of ours was present, so nothing changed"
    );
    assert_eq!(fake.calls().len(), 2);
}

#[test]
fn paths_with_quotes_and_backslashes_are_escaped_in_the_plist_array() {
    let literal = plist_array_literal(&["a \"quoted\" \\path".to_string()]);
    assert_eq!(literal, "( \"a \\\"quoted\\\" \\\\path\" )");
}

#[test]
fn empty_list_is_the_empty_plist_array_literal() {
    let literal = plist_array_literal(&[]);
    assert_eq!(literal, "( )");
}

/// Item 24: `installed` is whatever the caller says it is — this module never stats
/// `/Applications/Firefox.app` behind the caller's back any more. The doctor is handed a
/// scratch `system_root` for exactly this reason.
#[test]
fn read_policy_reports_the_installed_flag_it_was_given_and_never_probes_the_real_machine() {
    let script = || {
        vec![
            fail(1, "missing key"),
            ok("exported-plist-bytes"),
            ok(r#"{"Install":[]}"#),
        ]
    };
    let fake = FakeRunner::new(script());
    assert!(
        read_policy(&fake, Path::new("/a/ca.pem"), true)
            .unwrap()
            .installed
    );
    let fake = FakeRunner::new(script());
    assert!(
        !read_policy(&fake, Path::new("/a/ca.pem"), false)
            .unwrap()
            .installed
    );
}
