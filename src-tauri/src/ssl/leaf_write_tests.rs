use super::tests::{pem_blocks, root, sans};
use super::*;
use crate::ssl::ca::chain_fingerprints;
use crate::ssl::ca::{generate_ca, read_cert_info};

#[test]
fn refuses_to_write_through_a_symlinked_certificate_directory() {
    let (_tmp, paths) = root();
    generate_ca(&paths).unwrap();
    let outside = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(paths.ssl_sites_dir()).unwrap();
    std::os::unix::fs::symlink(outside.path(), paths.ssl_site_dir("acmestore.test")).unwrap();
    assert!(issue(&paths, "acmestore.test", &sans()).is_err());
    assert!(!outside.path().join("cert.pem").exists());
}

/// The three files a server needs are one set: a reload that reads a new `key.pem` against an
/// old `cert.pem` serves a certificate nothing can verify. [`crate::ssl::ca::publish_set`]
/// renames them with nothing fallible in between and puts the previous set back when a rename
/// fails, so the directory is never caught holding a mixture of the two.
#[test]
fn the_key_the_leaf_and_the_fullchain_are_published_together() {
    let (_tmp, paths) = root();
    generate_ca(&paths).unwrap();
    issue(&paths, "shop.test", &["shop.test".into()]).unwrap();
    let before: Vec<String> = [
        paths.ssl_site_key("shop.test"),
        paths.ssl_site_leaf("shop.test"),
        paths.ssl_site_cert("shop.test"),
    ]
    .iter()
    .map(|p| std::fs::read_to_string(p).unwrap())
    .collect();

    // A staged set that is nothing like the one on disk, published with a failure injected
    // between the first and the second rename.
    let staging = crate::ssl::ca::Staging::new(&paths.ssl_site_dir("shop.test")).unwrap();
    let dir = staging.path().to_path_buf();
    for name in ["key.pem", "leaf.pem", "cert.pem"] {
        std::fs::write(dir.join(name), format!("new {name}\n")).unwrap();
    }
    let sabotage = |index: usize| {
        if index == 0 {
            // The next file vanishes, so its rename fails with ENOENT.
            let _ = std::fs::remove_file(dir.join("leaf.pem"));
        }
    };
    let outcome = crate::ssl::ca::publish_set(
        staging.path(),
        &[
            ("key.pem", &paths.ssl_site_key("shop.test")),
            ("leaf.pem", &paths.ssl_site_leaf("shop.test")),
            ("cert.pem", &paths.ssl_site_cert("shop.test")),
        ],
        Some(&sabotage),
    );

    assert!(outcome.is_err(), "the publish must report the failure");
    let after: Vec<String> = [
        paths.ssl_site_key("shop.test"),
        paths.ssl_site_leaf("shop.test"),
        paths.ssl_site_cert("shop.test"),
    ]
    .iter()
    .map(|p| std::fs::read_to_string(p).unwrap())
    .collect();
    assert_eq!(after, before, "all three old files, never a mixed set");
    drop(staging);
    assert!(!dir.exists(), "the staging directory goes with its guard");
}

/// `ensure` treats a missing `issued.json` as "not issued yet" (`up_to_date` returns false), so
/// the meta has to be the **last** thing `issue` writes. Pinned here because a later reader
/// would otherwise be free to "simplify" it into the set published above.
#[test]
fn issued_json_is_still_written_after_the_renames() {
    let (_tmp, paths) = root();
    generate_ca(&paths).unwrap();
    issue(&paths, "shop.test", &["shop.test".into()]).unwrap();
    let meta = std::fs::metadata(paths.ssl_site_meta("shop.test"))
        .unwrap()
        .modified()
        .unwrap();
    for path in [
        paths.ssl_site_key("shop.test"),
        paths.ssl_site_leaf("shop.test"),
        paths.ssl_site_cert("shop.test"),
    ] {
        let written = std::fs::metadata(&path).unwrap().modified().unwrap();
        assert!(
            meta >= written,
            "{} was written after issued.json",
            path.display()
        );
    }
}

/// The property the "written last" comment promises: a crash between the renames and the meta
/// write leaves three files that belong together and no meta, and `ensure` issues again.
#[test]
fn a_crash_between_the_renames_and_the_meta_leaves_a_consistent_set_that_ensure_re_issues() {
    let (_tmp, paths) = root();
    generate_ca(&paths).unwrap();
    let sans = vec!["shop.test".to_string()];
    issue(&paths, "shop.test", &sans).unwrap();
    let first = read_cert_info(&paths.ssl_site_leaf("shop.test"))
        .unwrap()
        .fingerprint;
    // The crash: everything is on disk except the meta.
    std::fs::remove_file(paths.ssl_site_meta("shop.test")).unwrap();

    assert!(
        ensure(&paths, "shop.test", &sans).unwrap(),
        "no meta means not issued yet"
    );

    assert!(paths.ssl_site_meta("shop.test").is_file());
    let second = read_cert_info(&paths.ssl_site_leaf("shop.test"))
        .unwrap()
        .fingerprint;
    assert_ne!(first, second, "a new certificate was written");
    assert_eq!(pem_blocks(&paths.ssl_site_cert("shop.test")), 2);
    assert!(
        !ensure(&paths, "shop.test", &sans).unwrap(),
        "and the re-issued set is complete"
    );
}

/// A publish that cannot finish must not leave its staging directory in `ssl/sites/<name>/`:
/// nginx globs that directory, and `up_to_date` would keep seeing a half-written set.
#[test]
fn a_failed_render_leaves_no_tmp_directory_behind() {
    let (_tmp, paths) = root();
    generate_ca(&paths).unwrap();
    let sans = vec!["shop.test".to_string()];
    issue(&paths, "shop.test", &sans).unwrap();
    let key = paths.ssl_site_key("shop.test");
    let before = std::fs::read_to_string(&key).unwrap();
    // An immutable target is the one way to make a rename fail unprivileged.
    assert!(std::process::Command::new("/usr/bin/chflags")
        .arg("uchg")
        .arg(&key)
        .status()
        .unwrap()
        .success());

    let outcome = issue(&paths, "shop.test", &sans);

    let leftovers: Vec<String> = std::fs::read_dir(paths.ssl_site_dir("shop.test"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with(".tmp-"))
        .collect();
    // Undo the flag before the assertions so the temp root can always be cleaned up.
    let _ = std::process::Command::new("/usr/bin/chflags")
        .arg("nouchg")
        .arg(&key)
        .status();
    assert!(outcome.is_err(), "the write really has to fail here");
    assert!(leftovers.is_empty(), "stray staging dir(s): {leftovers:?}");
    assert_eq!(
        std::fs::read_to_string(&key).unwrap(),
        before,
        "and the old key is still the one on disk"
    );
}

/// A CA key that is gone cannot sign anything: `issue` says so instead of producing a leaf no
/// browser could verify, and `ensure_default` repairs the whole set by regenerating the CA.
#[test]
fn a_missing_ca_key_regenerates_the_set_instead_of_signing_with_a_mismatched_one() {
    let (_tmp, paths) = root();
    let tlds = vec!["test".to_string()];
    ensure_default(&paths, &tlds).unwrap();
    let first_ca = read_cert_info(&paths.ssl_ca_cert()).unwrap().fingerprint;
    std::fs::remove_file(paths.ssl_ca_key()).unwrap();

    assert!(
        issue(&paths, DEFAULT_CERT, &default_sans(&tlds)).is_err(),
        "signing without the CA key is not an option"
    );

    let outcome = ensure_default(&paths, &tlds).unwrap();
    assert!(outcome.ca_created && outcome.leaf_issued);
    let new_ca = read_cert_info(&paths.ssl_ca_cert()).unwrap().fingerprint;
    assert_ne!(new_ca, first_ca);
    assert_eq!(
        chain_fingerprints(&std::fs::read_to_string(paths.ssl_site_cert(DEFAULT_CERT)).unwrap())
            .unwrap()
            .1,
        new_ca,
        "the re-issued chain carries the new CA"
    );
}
