use super::*;
use crate::core::errors::ErrorKind;
use crate::core::paths::Paths;

struct Fixture {
    _tmp: tempfile::TempDir,
    paths: Paths,
    project: std::path::PathBuf,
}

fn fixture() -> Fixture {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path().join("root"));
    paths.ensure_layout().unwrap();
    let project = tmp.path().join("projects/shop");
    std::fs::create_dir_all(project.join("public")).unwrap();
    Fixture {
        _tmp: tmp,
        paths,
        project,
    }
}

#[test]
fn public_path_is_relative_and_cannot_climb_out() {
    assert!(valid_public_path(""));
    assert!(valid_public_path("public"));
    assert!(valid_public_path("web/public"));
    assert!(!valid_public_path("/public"));
    assert!(!valid_public_path("../public"));
    assert!(!valid_public_path("public/../../etc"));
    assert!(!valid_public_path("./public"));
}

#[test]
fn nginx_cannot_represent_quote_backslash_dollar_or_control_characters() {
    for ok in ["public", "my project's site", "a;b{c}d#e", "şğüöçİı"] {
        assert!(
            !has_nginx_unsafe_char(ok),
            "{ok:?} should be safe inside a quoted nginx token"
        );
    }
    for bad in ["a\"b", "a\\b", "a$b", "a\nb", "a\tb"] {
        assert!(has_nginx_unsafe_char(bad), "{bad:?} should be rejected");
    }
}

#[test]
fn the_folder_must_exist_and_may_not_be_inside_stackports_own_tree() {
    let f = fixture();

    let missing =
        canonical_site_path(&f.paths, &f.project.join("nope").display().to_string()).unwrap_err();
    assert_eq!(missing.kind, ErrorKind::NotFound);

    std::fs::write(f.project.join("file.txt"), b"x").unwrap();
    assert!(
        canonical_site_path(&f.paths, &f.project.join("file.txt").display().to_string()).is_err(),
        "a file is not a document root"
    );

    assert!(
        canonical_site_path(&f.paths, &f.paths.config().display().to_string()).is_err(),
        "a document root inside config/ would serve stackport.json over HTTP"
    );

    // …but anywhere under www/ is exactly where projects are meant to live
    let inside = f.paths.www().join("blog");
    std::fs::create_dir_all(&inside).unwrap();
    assert!(canonical_site_path(&f.paths, &inside.display().to_string()).is_ok());

    // a relative path never reaches the filesystem
    assert!(canonical_site_path(&f.paths, "www/shop").is_err());
    assert!(canonical_site_path(&f.paths, "   ").is_err());
}

#[test]
fn a_folder_path_with_an_nginx_unsafe_character_is_refused_but_common_punctuation_is_allowed() {
    let f = fixture();
    let parent = f.project.parent().unwrap().to_path_buf();

    let ok_dir = parent.join("my project's site");
    std::fs::create_dir_all(&ok_dir).unwrap();
    assert!(canonical_site_path(&f.paths, &ok_dir.display().to_string()).is_ok());

    for (label, name) in [
        ("dollar", "evil$dir"),
        ("quote", "evil\"dir"),
        ("backslash", "evil\\dir"),
        ("newline", "evil\ndir"),
    ] {
        let dir = parent.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        let err = canonical_site_path(&f.paths, &dir.display().to_string()).unwrap_err();
        assert_eq!(err.kind, ErrorKind::InvalidInput, "{label}");
        assert_eq!(err.message, NGINX_UNSAFE_MESSAGE, "{label}");
        assert_eq!(err.hint, Some(NGINX_UNSAFE_HINT.into()), "{label}");
    }
}

#[test]
fn the_www_folder_itself_is_not_a_valid_site_path() {
    let f = fixture();
    let err = canonical_site_path(&f.paths, &f.paths.www().display().to_string()).unwrap_err();
    assert_eq!(err.kind, ErrorKind::InvalidInput);
    assert!(err.hint.unwrap().contains("www klasörünün içinden"));
}

#[test]
fn a_symlink_inside_www_pointing_at_config_is_rejected() {
    let f = fixture();
    let link = f.paths.www().join("sneaky");
    std::os::unix::fs::symlink(f.paths.config(), &link).unwrap();
    let err = canonical_site_path(&f.paths, &link.display().to_string()).unwrap_err();
    assert_eq!(err.kind, ErrorKind::InvalidInput);
}

#[test]
fn a_different_letter_case_resolves_to_the_same_canonical_path() {
    let f = fixture();
    let cased = f.project.with_file_name("SHOP");
    // Only meaningful on a case-insensitive volume (APFS's default, but not guaranteed): skip
    // gracefully when the filesystem under the test's temp root is case-sensitive.
    if std::fs::metadata(&cased).is_err() {
        eprintln!(
            "skipping a_different_letter_case_resolves_to_the_same_canonical_path: \
             case-sensitive filesystem"
        );
        return;
    }
    assert_eq!(
        canonical_site_path(&f.paths, cased.to_str().unwrap()).unwrap(),
        std::fs::canonicalize(&f.project).unwrap()
    );
}
