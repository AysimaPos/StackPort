use super::render_tests::root;
use super::*;
use crate::core::paths::Paths;
use crate::nginx::testkit::{layout, layout_unknown, site};
use crate::sites::model::SiteKind;

/// Files that live in `config/nginx/sites/` but do not belong to a site: the two generated
/// servers and whatever the user drops next to them.
const NOT_OURS: [&str; 3] = ["00-default.conf", "10-phpmyadmin.conf", "mine.conf"];

#[test]
fn render_all_writes_creates_the_custom_dir_and_prunes_sites_that_are_gone() {
    let (_tmp, paths) = root();
    let one = site(SiteKind::Laravel);
    let mut two = site(SiteKind::Static);
    two.id = "blog".into();
    two.domain = "blog.test".into();
    two.aliases.clear();

    render_all_sites(
        &paths,
        &layout(&paths, vec![one.clone(), two.clone()], false),
    )
    .unwrap();
    assert!(paths.nginx_site_conf("acmestore").is_file());
    assert!(paths.nginx_site_conf("blog").is_file());
    assert!(paths
        .nginx_site_custom_dir("blog")
        .join("README.txt")
        .is_file());
    assert!(paths.site_log_dir().is_dir());

    // the user drops a file into one custom dir; the other is left as StackPort made it
    std::fs::write(
        paths.nginx_site_custom_dir("acmestore").join("extra.conf"),
        "# mine\n",
    )
    .unwrap();

    // the two generated servers this directory is shared with, plus a file the user dropped in:
    // the prune loop must not touch a single one of them
    for name in NOT_OURS {
        std::fs::write(paths.nginx_sites_dir().join(name), "# keep\n").unwrap();
    }

    render_all_sites(&paths, &layout(&paths, vec![one], false)).unwrap();
    assert!(
        !paths.nginx_site_conf("blog").exists(),
        "stale vhost removed"
    );
    assert!(
        !paths.nginx_site_custom_dir("blog").exists(),
        "an untouched custom dir goes with its site"
    );
    assert_eq!(
        std::fs::read_to_string(paths.nginx_site_custom_dir("acmestore").join("extra.conf"))
            .unwrap(),
        "# mine\n"
    );
    for name in NOT_OURS {
        assert_eq!(
            std::fs::read_to_string(paths.nginx_sites_dir().join(name)).unwrap(),
            "# keep\n",
            "the prune loop may only ever remove 20-<id>.conf and <id>.custom: {name}"
        );
    }
}

#[test]
fn an_unknown_site_list_leaves_existing_site_files_alone() {
    // `sites.json` could not be parsed: nginx must keep serving whatever is already generated,
    // and StackPort must not render, prune or delete a single site file (controller ruling).
    let (_tmp, paths) = root();
    render_all_sites(
        &paths,
        &layout(&paths, vec![site(SiteKind::Laravel)], false),
    )
    .unwrap();
    std::fs::write(
        paths.nginx_site_custom_dir("acmestore").join("extra.conf"),
        "# mine\n",
    )
    .unwrap();
    let before = std::fs::read_to_string(paths.nginx_site_conf("acmestore")).unwrap();

    render_all_sites(&paths, &layout_unknown(&paths, false)).unwrap();

    assert_eq!(
        std::fs::read_to_string(paths.nginx_site_conf("acmestore")).unwrap(),
        before,
        "an unknown list never re-renders a vhost either"
    );
    assert!(paths
        .nginx_site_custom_dir("acmestore")
        .join("extra.conf")
        .is_file());
    assert!(paths
        .nginx_site_custom_dir("acmestore")
        .join("README.txt")
        .is_file());

    // …while a *known*, empty list is still the real "there are no sites" answer and prunes.
    render_all_sites(&paths, &layout(&paths, Vec::new(), false)).unwrap();
    assert!(!paths.nginx_site_conf("acmestore").exists());
}

#[test]
fn remove_site_files_keeps_a_custom_dir_the_user_wrote_into() {
    let (_tmp, paths) = root();
    render_all_sites(
        &paths,
        &layout(&paths, vec![site(SiteKind::Laravel)], false),
    )
    .unwrap();
    std::fs::write(
        paths.nginx_site_custom_dir("acmestore").join("extra.conf"),
        "# mine\n",
    )
    .unwrap();
    remove_site_files(&paths, "acmestore").unwrap();
    assert!(!paths.nginx_site_conf("acmestore").exists());
    assert!(paths
        .nginx_site_custom_dir("acmestore")
        .join("extra.conf")
        .is_file());
}

/// `conf_name` is the candidate tree's spelling of the `20-<id>.conf` rule that
/// `Paths::nginx_site_conf` owns for the live directory; they must never drift apart, and
/// `id_of_conf` must read back exactly what `conf_name` writes.
#[test]
fn the_candidate_and_the_live_vhost_share_one_file_name_rule() {
    let paths = Paths::new("/Applications/StackPort");
    assert_eq!(
        paths
            .nginx_site_conf("acmestore")
            .file_name()
            .unwrap()
            .to_string_lossy(),
        conf_name("acmestore")
    );
    assert_eq!(id_of_conf(&conf_name("acmestore")), Some("acmestore"));
    assert_eq!(id_of_conf("00-default.conf"), None);
    assert_eq!(id_of_conf("acmestore.custom"), None);
}
