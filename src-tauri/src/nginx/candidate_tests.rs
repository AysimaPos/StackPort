use super::*;
use crate::core::paths::Paths;
use crate::nginx::sites::render_all_sites;
use crate::nginx::testkit;
use crate::sites::model::SiteKind;

fn root() -> (tempfile::TempDir, Paths) {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    std::fs::create_dir_all(paths.nginx_sites_dir()).unwrap();
    (tmp, paths)
}

#[test]
fn an_unknown_site_list_still_validates_the_vhosts_that_are_on_disk() {
    let (_tmp, paths) = root();
    render_all_sites(
        &paths,
        &testkit::layout(&paths, vec![testkit::site(SiteKind::Laravel)], false),
    )
    .unwrap();
    std::fs::write(
        paths.nginx_sites_dir().join("00-default.conf"),
        "# default\n",
    )
    .unwrap();
    let dir = paths.nginx_tmp_dir().join("candidate-unknown");

    write_candidate_tree(&paths, &dir, &testkit::layout_unknown(&paths, false)).unwrap();

    assert_eq!(
        std::fs::read_to_string(dir.join("sites/20-acmestore.conf")).unwrap(),
        std::fs::read_to_string(paths.nginx_site_conf("acmestore")).unwrap(),
        "the live vhost is copied verbatim so nginx -t still judges the real set"
    );
    assert!(dir.join("sites/00-default.conf").is_file());
}

/// With an unknown site list the candidate is built from whatever is live, so a sites directory
/// that cannot be listed has to fail loudly: a green `nginx -t` over an empty set would be a
/// verdict on a configuration nginx is not serving.
#[test]
fn an_unreadable_sites_directory_fails_instead_of_validating_an_empty_set() {
    let (_tmp, paths) = root();
    // a plain file where the directory should be: read_dir answers ENOTDIR, no permissions games
    std::fs::remove_dir_all(paths.nginx_sites_dir()).unwrap();
    std::fs::write(paths.nginx_sites_dir(), "not a directory\n").unwrap();
    let dir = paths.nginx_tmp_dir().join("candidate-broken");

    let err =
        write_candidate_tree(&paths, &dir, &testkit::layout_unknown(&paths, false)).unwrap_err();

    assert_eq!(err.kind, crate::core::errors::ErrorKind::Io);
    assert!(!dir.join("nginx.conf").exists(), "no candidate to test");
}

/// A sites directory that is simply not there yet holds no vhosts — that is an answer, not a
/// failure, and the candidate is the empty set it really is.
#[test]
fn a_missing_sites_directory_is_an_empty_candidate_not_an_error() {
    let (_tmp, paths) = root();
    std::fs::remove_dir_all(paths.nginx_sites_dir()).unwrap();
    let dir = paths.nginx_tmp_dir().join("candidate-missing");

    write_candidate_tree(&paths, &dir, &testkit::layout_unknown(&paths, false)).unwrap();

    assert!(dir.join("nginx.conf").is_file());
    assert_eq!(std::fs::read_dir(dir.join("sites")).unwrap().count(), 0);
}

#[test]
fn the_candidate_tree_holds_every_site_plus_the_existing_generated_servers() {
    let (_tmp, paths) = root();
    std::fs::write(
        paths.nginx_sites_dir().join("00-default.conf"),
        "# default\n",
    )
    .unwrap();
    std::fs::write(
        paths.nginx_sites_dir().join("10-phpmyadmin.conf"),
        "# pma\n",
    )
    .unwrap();
    let dir = paths.nginx_tmp_dir().join("candidate");
    let l = testkit::layout(&paths, vec![testkit::site(SiteKind::Laravel)], false);

    write_candidate_tree(&paths, &dir, &l).unwrap();

    assert!(dir.join("nginx.conf").is_file());
    assert!(dir.join("sites/20-acmestore.conf").is_file());
    assert_eq!(
        std::fs::read_to_string(dir.join("sites/00-default.conf")).unwrap(),
        "# default\n"
    );
    assert!(dir.join("sites/10-phpmyadmin.conf").is_file());
    let conf = std::fs::read_to_string(dir.join("nginx.conf")).unwrap();
    assert!(conf.contains(&format!("include {}/sites/*.conf;", dir.display())));
    // the live vhost is untouched: validation never writes into config/nginx/sites
    assert!(!paths.nginx_site_conf("acmestore").exists());
}

#[test]
fn validate_candidate_runs_nginx_on_the_temp_tree_and_cleans_up() {
    let (tmp, paths) = root();
    let fake = tmp.path().join("nginx");
    std::fs::write(
        &fake,
        "#!/bin/sh\nfor a in \"$@\"; do echo \"$a\" >> \"$(dirname \"$0\")/args.txt\"; done\necho 'syntax is ok' >&2\n",
    )
    .unwrap();
    crate::core::fsx::set_mode(&fake, 0o755).unwrap();
    let l = testkit::layout(&paths, vec![testkit::site(SiteKind::Laravel)], false);

    let out = validate_candidate(&paths, &fake, &l).unwrap();
    assert!(out.contains("syntax is ok"));
    let args = std::fs::read_to_string(tmp.path().join("args.txt")).unwrap();
    assert!(args.contains("validate/"), "{args}");
    assert!(args.contains("-t"));
    assert_eq!(
        std::fs::read_dir(paths.nginx_tmp_dir().join("validate"))
            .unwrap()
            .count(),
        0,
        "the scratch directory is removed whether or not nginx liked it"
    );
}

#[test]
fn validate_candidate_reports_a_rejection_as_config_invalid() {
    let (tmp, paths) = root();
    let fake = tmp.path().join("nginx");
    std::fs::write(
        &fake,
        "#!/bin/sh\necho 'nginx: [emerg] duplicate server name' >&2\nexit 1\n",
    )
    .unwrap();
    crate::core::fsx::set_mode(&fake, 0o755).unwrap();
    let l = testkit::layout(&paths, vec![testkit::site(SiteKind::Laravel)], false);
    let err = validate_candidate(&paths, &fake, &l).unwrap_err();
    assert_eq!(err.kind, crate::core::errors::ErrorKind::ConfigInvalid);
    assert!(err.details.unwrap().contains("duplicate server name"));
    assert_eq!(
        std::fs::read_dir(paths.nginx_tmp_dir().join("validate"))
            .unwrap()
            .count(),
        0
    );
}

/// A write that fails halfway through the candidate tree must leave nothing behind under
/// `nginx/tmp/validate/` — the scratch directory is removed whether or not nginx liked what it
/// found, and "the write itself blew up" is the one path that never reached nginx at all.
///
/// `fsx::write_atomic_with_mode` cannot be made to fail from a test without root or a
/// read-only filesystem, hence the [`CandidateIo`] seam.
#[test]
fn a_failed_candidate_write_leaves_no_candidate_file_behind() {
    struct FailingIo;
    impl CandidateIo for FailingIo {
        fn write(&self, _: &Path, _: &[u8]) -> AppResult<()> {
            Err(crate::core::errors::AppError::new(
                crate::core::errors::ErrorKind::Io,
                "disk dolu",
            ))
        }
    }

    let (tmp, paths) = root();
    let fake = tmp.path().join("nginx");
    std::fs::write(&fake, "#!/bin/sh\necho 'syntax is ok' >&2\n").unwrap();
    crate::core::fsx::set_mode(&fake, 0o755).unwrap();
    let l = testkit::layout(&paths, vec![testkit::site(SiteKind::Laravel)], false);

    let err = validate_candidate_with(&FailingIo, &paths, &fake, &l).unwrap_err();

    assert_eq!(err.kind, crate::core::errors::ErrorKind::Io);
    let validate_root = paths.nginx_tmp_dir().join("validate");
    let left: Vec<_> = std::fs::read_dir(&validate_root)
        .map(|d| d.filter_map(Result::ok).map(|e| e.path()).collect())
        .unwrap_or_default();
    assert!(left.is_empty(), "scratch directories left behind: {left:?}");
}
