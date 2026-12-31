use super::load_tests::{root_with_www, row, write_one};
use super::*;
use crate::core::paths::Paths;

/// Every row is re-validated on load (controller ruling P8): a value hand-edited into
/// `sites.json` reaches a file name, a `remove_dir_all` and the nginx template, so nothing is
/// trusted merely because serde could deserialise it. A bad row refuses the whole file, names
/// the row and the field, and — as always under P1 — leaves the file exactly as it is.
#[test]
fn a_row_whose_id_is_not_a_slug_is_refused_and_the_file_is_left_alone() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let text = format!(
        r#"{{"version":1,"sites":[{}]}}"#,
        row("../../x", "x.test", "256m")
    );
    std::fs::write(paths.sites_file(), &text).unwrap();

    let err = load(&paths).unwrap_err();
    assert_eq!(err.kind, crate::core::errors::ErrorKind::ConfigInvalid);
    assert!(
        err.message.contains("geçersiz bir kayıt"),
        "{}",
        err.message
    );
    let hint = err.hint.unwrap();
    assert!(hint.contains("../../x"), "the row is named: {hint}");
    assert!(hint.contains("id"), "the field is named: {hint}");
    assert!(err.details.unwrap().contains("slug"));
    assert_eq!(std::fs::read_to_string(paths.sites_file()).unwrap(), text);
    assert!(!paths.backups().join("sites").exists());
}

#[test]
fn a_row_with_an_upper_case_or_malformed_domain_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    for bad in ["SHOP.test", "shop..test", "-shop.test"] {
        write_one(&paths, &row("shop", bad, "256m"));
        let err = load(&paths).unwrap_err();
        assert_eq!(
            err.kind,
            crate::core::errors::ErrorKind::ConfigInvalid,
            "{bad}"
        );
        assert!(err.hint.unwrap().contains("domain"), "{bad}");
    }
    // an alias is held to the same rule as the domain
    write_one(
        &paths,
        &row("shop", "shop.test", "256m")
            .replace(r#""aliases":[]"#, r#""aliases":["WWW.shop.test"]"#),
    );
    assert!(load(&paths).unwrap_err().hint.unwrap().contains("aliases"));
}

#[test]
fn a_row_whose_max_body_size_could_break_the_vhost_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    write_one(&paths, &row("shop", "shop.test", "1m; }"));
    let err = load(&paths).unwrap_err();
    assert_eq!(err.kind, crate::core::errors::ErrorKind::ConfigInvalid);
    assert!(
        err.hint.unwrap().contains("maxBodySize"),
        "{:?}",
        err.details
    );
}

#[test]
fn a_relative_or_nginx_hostile_path_is_refused_but_a_missing_folder_is_not() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();

    for (bad, field) in [
        (r#""path":"relative/x""#, "path"),
        (r#""path":"/tmp/ev$il""#, "path"),
        (r#""publicPath":"../etc""#, "publicPath"),
        (r#""publicPath":"pub\"lic""#, "publicPath"),
        (r#""php":"eight""#, "php"),
    ] {
        let base = row("shop", "shop.test", "256m");
        let key = bad.split(':').next().unwrap();
        let start = base.find(key).unwrap();
        let end = base[start..].find([',', '}']).unwrap() + start;
        write_one(&paths, &format!("{}{bad}{}", &base[..start], &base[end..]));
        let err = load(&paths).unwrap_err();
        assert_eq!(
            err.kind,
            crate::core::errors::ErrorKind::ConfigInvalid,
            "{bad}"
        );
        assert!(err.hint.unwrap().contains(field), "{bad}");
    }

    // A folder that has been moved away is a doctor finding, not a load error: the row itself
    // is still well-formed, and refusing it would hide every other site too.
    write_one(&paths, &row("shop", "shop.test", "256m"));
    assert_eq!(load(&paths).unwrap().len(), 1);
}

#[test]
fn two_rows_with_the_same_id_are_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    std::fs::write(
        paths.sites_file(),
        format!(
            r#"{{"version":1,"sites":[{},{}]}}"#,
            row("shop", "shop.test", "256m"),
            row("shop", "blog.test", "256m")
        ),
    )
    .unwrap();
    let err = load(&paths).unwrap_err();
    assert_eq!(err.kind, crate::core::errors::ErrorKind::ConfigInvalid);
    let hint = err.hint.unwrap();
    assert!(hint.contains("shop") && hint.contains("id"), "{hint}");
    assert!(err.details.unwrap().contains("duplicate"));
}

/// The one-row file with its `path` replaced — the field `validate_stored` has to judge against
/// the StackPort root.
fn row_with_path(path: &std::path::Path) -> String {
    row("shop", "shop.test", "256m").replace(
        r#""path":"/tmp/x""#,
        &format!(r#""path":"{}""#, path.display()),
    )
}

/// The form refuses a folder inside the StackPort root that is not under `www/`, because
/// `root "<the StackPort root>";` makes nginx serve `config/stackport.json` (the MySQL root
/// password) and the CA key. A hand-edited row must be refused by the same rule.
#[test]
fn a_row_whose_path_is_inside_stackports_own_tree_is_refused_and_the_file_is_left_alone() {
    let (tmp, paths) = root_with_www();
    // A project folder that is a *symlink* to the root: the form canonicalises before it
    // compares, so this is the shape that gets past a purely lexical check.
    let link = tmp.path().join("sneaky");
    std::os::unix::fs::symlink(paths.root(), &link).unwrap();

    for (label, path) in [
        ("the root itself", paths.root().to_path_buf()),
        ("config/", paths.config()),
        ("a symlink to the root", link),
        ("www/ itself", paths.www()),
        // Not on disk, so only the lexical form can judge it — and it still must not load.
        (
            "a folder inside the root that is gone",
            paths.config().join("gone"),
        ),
    ] {
        let text = format!(r#"{{"version":1,"sites":[{}]}}"#, row_with_path(&path));
        std::fs::write(paths.sites_file(), &text).unwrap();

        let err = load(&paths).unwrap_err();
        assert_eq!(
            err.kind,
            crate::core::errors::ErrorKind::ConfigInvalid,
            "{label}"
        );
        let hint = err.hint.unwrap();
        assert!(hint.contains("shop"), "{label}: the row is named: {hint}");
        assert!(hint.contains("path"), "{label}: the field is named: {hint}");
        assert_eq!(
            std::fs::read_to_string(paths.sites_file()).unwrap(),
            text,
            "{label}: a refused file is left byte for byte"
        );
    }
}

#[test]
fn a_path_under_www_or_outside_the_root_loads_even_when_the_folder_is_gone() {
    let (tmp, paths) = root_with_www();
    let inside = paths.www().join("shop");
    std::fs::create_dir_all(&inside).unwrap();
    let outside = tmp.path().join("projects/shop");
    std::fs::create_dir_all(&outside).unwrap();

    for path in [
        inside,
        outside,
        // Moved away or on an unmounted volume: still a well-formed row, and its absence is a
        // doctor finding — refusing it here would hide every other site with it.
        tmp.path().join("moved-away/shop"),
    ] {
        write_one(&paths, &row_with_path(&path));
        assert_eq!(load(&paths).unwrap().len(), 1, "{}", path.display());
    }
}

#[test]
fn a_row_is_bounded_by_the_same_name_length_and_alias_count_as_the_form() {
    let (_tmp, paths) = root_with_www();
    let base = row("shop", "shop.test", "256m");

    for (label, name) in [
        ("81 characters", "x".repeat(81)),
        ("empty", String::new()),
        ("blank", "   ".to_string()),
    ] {
        write_one(
            &paths,
            &base.replace(r#""name":"X""#, &format!(r#""name":"{name}""#)),
        );
        let err = load(&paths).unwrap_err();
        assert_eq!(
            err.kind,
            crate::core::errors::ErrorKind::ConfigInvalid,
            "{label}"
        );
        assert!(err.hint.unwrap().contains("name"), "{label}");
    }

    let aliases: Vec<String> = (0..11).map(|i| format!(r#""a{i}.shop.test""#)).collect();
    write_one(
        &paths,
        &base.replace(
            r#""aliases":[]"#,
            &format!(r#""aliases":[{}]"#, aliases.join(",")),
        ),
    );
    let err = load(&paths).unwrap_err();
    assert_eq!(err.kind, crate::core::errors::ErrorKind::ConfigInvalid);
    assert!(err.hint.unwrap().contains("aliases"));

    // …and 80 characters with ten aliases is still a row that loads.
    let ten: Vec<String> = (0..10).map(|i| format!(r#""a{i}.shop.test""#)).collect();
    write_one(
        &paths,
        &base
            .replace(r#""name":"X""#, &format!(r#""name":"{}""#, "x".repeat(80)))
            .replace(
                r#""aliases":[]"#,
                &format!(r#""aliases":[{}]"#, ten.join(",")),
            ),
    );
    assert_eq!(load(&paths).unwrap().len(), 1);
}
