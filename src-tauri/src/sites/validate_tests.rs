use super::*;
use crate::core::config::AppConfig;
use crate::core::paths::Paths;
use crate::sites::model::{Site, SiteForm, SiteKind};

fn config() -> AppConfig {
    AppConfig {
        tlds: vec!["test".into(), "localdev".into()],
        ..AppConfig::default()
    }
}

fn form(domain: &str, path: &str) -> SiteForm {
    SiteForm {
        name: String::new(),
        domain: domain.into(),
        aliases: Vec::new(),
        path: path.into(),
        public_path: "public".into(),
        kind: SiteKind::Laravel,
        php: Some("8.4".into()),
        ssl: true,
        force_https: true,
        max_body_size: "256m".into(),
    }
}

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

fn ctx<'a>(
    f: &'a Fixture,
    config: &'a AppConfig,
    php: &'a [String],
    existing: &'a [Site],
    editing: Option<&'a str>,
) -> FormContext<'a> {
    FormContext {
        paths: &f.paths,
        config,
        installed_php: php,
        existing,
        editing,
    }
}

fn site(id: &str, domain: &str) -> Site {
    Site {
        id: id.into(),
        name: domain.into(),
        domain: domain.into(),
        aliases: Vec::new(),
        path: "/tmp/x".into(),
        public_path: "public".into(),
        kind: SiteKind::Laravel,
        php: Some("8.4".into()),
        ssl: true,
        force_https: true,
        max_body_size: "256m".into(),
        created_at: "2026-09-17T10:00:00+03:00".into(),
    }
}

#[test]
fn a_valid_form_becomes_a_site_with_a_canonical_path_and_an_id() {
    let f = fixture();
    let c = config();
    let php = vec!["8.4".to_string()];
    let mut raw = form(" AcmeStore.TEST. ", f.project.to_str().unwrap());
    raw.name = "  ".into();
    let site = validate_form(&ctx(&f, &c, &php, &[], None), &raw).unwrap();
    assert_eq!(site.domain, "acmestore.test");
    assert_eq!(site.id, "acmestore");
    assert_eq!(
        site.name, "acmestore.test",
        "an empty name falls back to the domain"
    );
    assert_eq!(site.path, std::fs::canonicalize(&f.project).unwrap());
    assert_eq!(site.public_path, "public");
    // spec §5.3: `createdAt` is UTC with a `Z`, like every other timestamp StackPort stores.
    assert!(
        site.created_at.ends_with('Z'),
        "createdAt is UTC: {}",
        site.created_at
    );
    let parsed = chrono::DateTime::parse_from_rfc3339(&site.created_at).unwrap();
    assert_eq!(parsed.offset().local_minus_utc(), 0);
}

#[test]
fn the_domain_must_be_a_hostname_under_a_configured_tld() {
    let f = fixture();
    let c = config();
    let php = vec!["8.4".to_string()];
    let path = f.project.to_str().unwrap().to_string();
    for bad in ["shop.dev", "shop", "test", "sh op.test", "-shop.test", ""] {
        let err = validate_form(&ctx(&f, &c, &php, &[], None), &form(bad, &path)).unwrap_err();
        assert_eq!(
            err.kind,
            crate::core::errors::ErrorKind::InvalidInput,
            "{bad}"
        );
    }
    let hint = validate_form(&ctx(&f, &c, &php, &[], None), &form("shop.dev", &path))
        .unwrap_err()
        .hint
        .unwrap();
    assert!(
        hint.contains("DNS"),
        "an unknown suffix points at the DNS page: {hint}"
    );
    // `.localhost` always works, with or without a resolver file
    assert!(validate_form(
        &ctx(&f, &c, &php, &[], None),
        &form("shop.localhost", &path)
    )
    .is_ok());
}

#[test]
fn reserved_and_duplicate_names_are_refused_but_editing_a_site_keeps_its_own() {
    let f = fixture();
    let c = config();
    let php = vec!["8.4".to_string()];
    let path = f.project.to_str().unwrap().to_string();
    for reserved in [
        "localhost",
        "phpmyadmin.localhost",
        "phpmyadmin.test",
        "phpmyadmin.localdev",
    ] {
        let err = validate_form(&ctx(&f, &c, &php, &[], None), &form(reserved, &path)).unwrap_err();
        assert_eq!(
            err.kind,
            crate::core::errors::ErrorKind::InvalidInput,
            "{reserved}"
        );
    }
    let mut existing = site("shop", "shop.test");
    existing.aliases = vec!["www.shop.test".into()];
    let existing = vec![existing];

    assert!(validate_form(
        &ctx(&f, &c, &php, &existing, None),
        &form("SHOP.test", &path)
    )
    .is_err());
    let mut clashing = form("other.test", &path);
    clashing.aliases = vec!["www.shop.test".into()];
    assert!(validate_form(&ctx(&f, &c, &php, &existing, None), &clashing).is_err());

    // editing "shop" may keep shop.test and its alias
    let mut same = form("shop.test", &path);
    same.aliases = vec!["www.shop.test".into()];
    let saved = validate_form(&ctx(&f, &c, &php, &existing, Some("shop")), &same).unwrap();
    assert_eq!(saved.id, "shop", "editing never re-derives the id");
}

#[test]
fn aliases_are_normalised_deduplicated_and_bounded() {
    let f = fixture();
    let c = config();
    let php = vec!["8.4".to_string()];
    let path = f.project.to_str().unwrap().to_string();
    let mut raw = form("shop.test", &path);
    raw.aliases = vec![" WWW.shop.test ".into(), "www.shop.test".into(), "".into()];
    let site = validate_form(&ctx(&f, &c, &php, &[], None), &raw).unwrap();
    assert_eq!(site.aliases, vec!["www.shop.test".to_string()]);

    let mut too_many = form("shop.test", &path);
    too_many.aliases = (0..11).map(|i| format!("a{i}.shop.test")).collect();
    assert!(validate_form(&ctx(&f, &c, &php, &[], None), &too_many).is_err());

    let mut self_alias = form("shop.test", &path);
    self_alias.aliases = vec!["shop.test".into()];
    assert!(validate_form(&ctx(&f, &c, &php, &[], None), &self_alias).is_err());
}

#[test]
fn php_is_required_for_php_sites_and_forbidden_reasoning_is_explicit_for_static_ones() {
    let f = fixture();
    let c = config();
    let path = f.project.to_str().unwrap().to_string();
    let installed = vec!["8.4".to_string()];

    let mut wrong = form("shop.test", &path);
    wrong.php = Some("8.2".into());
    let err = validate_form(&ctx(&f, &c, &installed, &[], None), &wrong).unwrap_err();
    assert_eq!(err.kind, crate::core::errors::ErrorKind::NotInstalled);

    let mut none = form("shop.test", &path);
    none.php = None;
    assert!(validate_form(&ctx(&f, &c, &installed, &[], None), &none).is_err());

    let mut statik = form("shop.test", &path);
    statik.kind = SiteKind::Static;
    statik.php = Some("8.4".into());
    let saved = validate_form(&ctx(&f, &c, &installed, &[], None), &statik).unwrap();
    assert_eq!(saved.php, None, "a static site never keeps a PHP series");
}

#[test]
fn the_body_size_and_the_name_are_bounded() {
    let f = fixture();
    let c = config();
    let php = vec!["8.4".to_string()];
    let path = f.project.to_str().unwrap().to_string();
    let mut bad = form("shop.test", &path);
    bad.max_body_size = "256mb".into();
    assert!(validate_form(&ctx(&f, &c, &php, &[], None), &bad).is_err());
    let mut long = form("shop.test", &path);
    long.name = "x".repeat(200);
    assert!(validate_form(&ctx(&f, &c, &php, &[], None), &long).is_err());
}

#[test]
fn a_public_path_with_an_nginx_unsafe_character_is_refused() {
    let f = fixture();
    let c = config();
    let php = vec!["8.4".to_string()];
    let path = f.project.to_str().unwrap().to_string();

    for bad in ["pub$lic", "pub\"lic", "pub\\lic", "pub\nlic"] {
        let mut raw = form("shop.test", &path);
        raw.public_path = bad.into();
        let err = validate_form(&ctx(&f, &c, &php, &[], None), &raw).unwrap_err();
        assert_eq!(
            err.kind,
            crate::core::errors::ErrorKind::InvalidInput,
            "{bad:?}"
        );
        assert!(err.message.contains("Public"), "{bad:?}: {}", err.message);
    }
}

#[test]
fn everything_validate_form_produces_survives_the_stored_row_check() {
    let f = fixture();
    let c = config();
    let php = vec!["8.4".to_string()];

    // The awkward end of the form: a padded name, mixed-case aliases with a trailing dot, a
    // public path wrapped in slashes. Whatever `validate_form` normalises those into has to be
    // something `validate_stored` accepts again on the next load, or a site saved through the
    // UI could make its own `sites.json` unreadable.
    let mut rich = form("shop.test", f.project.to_str().unwrap());
    rich.name = "  Shop  ".into();
    rich.aliases = vec!["WWW.Shop.test".into(), "shop.localdev.".into()];
    rich.public_path = "/web/public/".into();
    rich.max_body_size = "1g".into();
    let site = validate_form(&ctx(&f, &c, &php, &[], None), &rich).unwrap();
    assert_eq!(site.public_path, "web/public");
    assert_eq!(site.aliases, vec!["www.shop.test", "shop.localdev"]);
    assert_eq!(validate_stored(&f.paths, &site), Ok(()));

    // …and so does the other shape: a static site under `.localhost` with no PHP and no
    // public folder at all.
    let mut statik = form("blog.localhost", f.project.to_str().unwrap());
    statik.kind = SiteKind::Static;
    statik.public_path = String::new();
    let site = validate_form(&ctx(&f, &c, &php, &[], None), &statik).unwrap();
    assert_eq!(site.php, None);
    assert_eq!(validate_stored(&f.paths, &site), Ok(()));
}
