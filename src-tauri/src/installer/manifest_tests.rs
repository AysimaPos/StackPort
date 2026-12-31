use super::*;

#[test]
fn bundled_manifest_parses_and_is_pinned() {
    let m = Manifest::bundled().unwrap();
    let php = m.package("php").expect("php package");
    assert!(php.versions.len() >= 4);
    assert_eq!(php.versions.iter().filter(|v| v.default).count(), 1);
    for v in &php.versions {
        for key in ["cli", "fpm"] {
            let a = v
                .assets
                .get(key)
                .unwrap_or_else(|| panic!("php {} lacks {key}", v.version));
            assert!(a.url.starts_with("https://"), "{}", a.url);
            assert_eq!(a.sha256.len(), 64, "sha256 not pinned for {}", a.url);
            assert!(a.sha256.chars().all(|c| c.is_ascii_hexdigit()));
            assert!(a.url.contains(&v.version));
        }
        assert_eq!(
            v.series.as_deref(),
            Some(crate::core::paths::php_series(&v.version).as_str())
        );
    }
    let cacert = m.package("cacert").expect("cacert package");
    assert_eq!(cacert.versions[0].assets["pem"].kind, ArchiveKind::File);
    assert_eq!(cacert.versions[0].assets["pem"].sha256.len(), 64);
}

/// `YYYYMMDDNN`. A file without a revision reads as 0, and then every cached catalog — however
/// old — would win over the build.
#[test]
fn bundled_manifest_carries_a_dated_revision() {
    let revision = Manifest::bundled().unwrap().revision;
    let (month, day) = (revision / 10_000 % 100, revision / 100 % 100);
    assert!(revision >= 2_026_123_101, "{revision}");
    assert!((1..=12).contains(&month) && (1..=31).contains(&day));
}

#[test]
fn asset_file_name_is_last_url_segment() {
    let a = Asset {
        url: "https://x/y/php-8.4.24-cli-macos-aarch64.tar.gz".into(),
        sha256: String::new(),
        size: None,
        kind: ArchiveKind::TarGz,
        strip_components: 0,
    };
    assert_eq!(a.file_name(), "php-8.4.24-cli-macos-aarch64.tar.gz");
}

#[test]
fn version_lookup() {
    let m = Manifest::bundled().unwrap();
    assert!(m.version("php", "8.4.28").is_some());
    assert!(m.version("php", "7.4.0").is_none());
    assert!(m.version("nope", "1").is_none());
}

#[test]
fn nginx_version_lists_four_pinned_build_sources() {
    let m = Manifest::bundled().unwrap();
    let nginx = m.default_version("nginx").expect("nginx default version");
    for key in ["nginx", "openssl", "pcre2", "zlib"] {
        let src = nginx
            .build
            .get(key)
            .unwrap_or_else(|| panic!("missing build source {key}"));
        assert!(src.url.starts_with("https://"), "{}", src.url);
        assert_eq!(src.sha256.len(), 64, "sha256 not pinned for {}", src.url);
        assert!(
            src.dir.starts_with(key),
            "dir {} should start with {key}",
            src.dir
        );
        assert!(
            src.url.contains(&src.dir),
            "{} should contain {}",
            src.url,
            src.dir
        );
    }
    assert!(nginx.assets.is_empty());
}

#[test]
fn phpmyadmin_zip_is_pinned() {
    let m = Manifest::bundled().unwrap();
    let pma = m
        .default_version("phpmyadmin")
        .expect("phpmyadmin default version");
    let zip = pma.assets.get("zip").expect("zip asset");
    assert_eq!(zip.kind, ArchiveKind::Zip);
    assert_eq!(zip.strip_components, 1);
    assert_eq!(
        zip.sha256,
        "2d2e13c735366d318425c78e4ee2cc8fc648d77faba3ddea2cd516e43885733f"
    );
}

#[test]
fn default_version_prefers_the_flagged_entry() {
    let m = Manifest::bundled().unwrap();
    assert_eq!(m.default_version("php").unwrap().version, "8.4.28");
    assert!(m.default_version("nope").is_none());
}

#[test]
fn bundled_manifest_pins_mysql_8_4() {
    let m = Manifest::bundled().unwrap();
    let mysql = m.packages.get("mysql").expect("mysql package");
    assert_eq!(mysql.name, "MySQL");
    let v = m.default_version("mysql").expect("default mysql version");
    assert_eq!(v.version, "8.4.13");
    assert_eq!(v.series.as_deref(), Some("8.4"));
    assert!(v.lts && v.default);
    let asset = v.assets.get("tarball").expect("tarball asset");
    assert_eq!(
        asset.url,
        "https://cdn.mysql.com/Downloads/MySQL-8.4/mysql-8.4.13-macos15-arm64.tar.gz"
    );
    assert_eq!(
        asset.sha256,
        "f324f8950e24d4147470bbc6a6ef0b90ef93b91d3fc74154b3d2ba085b44912a"
    );
    assert_eq!(asset.size, Some(165_362_783));
    assert_eq!(asset.strip_components, 1);
    assert_eq!(asset.file_name(), "mysql-8.4.13-macos15-arm64.tar.gz");
}
