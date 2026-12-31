use super::super::manifest::Manifest;
use crate::core::errors::ErrorKind;

fn valid_json() -> serde_json::Value {
    serde_json::json!({
        "version": 1,
        "packages": {
            "demo": {
                "name": "Demo",
                "kind": "runtime",
                "versions": [{
                    "version": "1.2.3",
                    "series": "1.2",
                    "default": true,
                    "assets": {
                        "cli": {
                            "url": "https://example.com/demo-1.2.3.tar.gz",
                            "sha256": "a".repeat(64),
                            "stripComponents": 1
                        }
                    },
                    "build": {
                        "src": {
                            "url": "https://example.com/demo-1.2.3-src.tar.gz",
                            "sha256": "b".repeat(64),
                            "dir": "demo-1.2.3"
                        }
                    }
                }]
            }
        }
    })
}

fn from_json(value: serde_json::Value) -> Manifest {
    serde_json::from_value(value).unwrap()
}

#[test]
fn validate_accepts_the_bundled_and_a_well_formed_manifest() {
    Manifest::bundled().unwrap().validate().unwrap();
    from_json(valid_json()).validate().unwrap();
}

#[test]
fn validate_rejects_a_bad_sha256() {
    let mut v = valid_json();
    v["packages"]["demo"]["versions"][0]["assets"]["cli"]["sha256"] = "abc".into();
    assert_eq!(
        from_json(v).validate().unwrap_err().kind,
        ErrorKind::InvalidInput
    );
}

#[test]
fn validate_rejects_a_non_https_asset_or_build_url() {
    let mut v = valid_json();
    v["packages"]["demo"]["versions"][0]["assets"]["cli"]["url"] =
        "http://example.com/demo.tar.gz".into();
    assert!(from_json(v).validate().is_err());

    let mut v = valid_json();
    v["packages"]["demo"]["versions"][0]["build"]["src"]["url"] =
        "http://example.com/demo-src.tar.gz".into();
    assert!(from_json(v).validate().is_err());
}

#[test]
fn validate_rejects_a_dotdot_version() {
    let mut v = valid_json();
    v["packages"]["demo"]["versions"][0]["version"] = "../escape".into();
    assert!(from_json(v).validate().is_err());
}

#[test]
fn validate_rejects_an_unsafe_file_name() {
    let mut v = valid_json();
    v["packages"]["demo"]["versions"][0]["assets"]["cli"]["url"] = "https://example.com/..".into();
    assert!(from_json(v).validate().is_err());

    let mut v = valid_json();
    v["packages"]["demo"]["versions"][0]["build"]["src"]["url"] = "https://example.com/".into();
    assert!(from_json(v).validate().is_err());
}

#[test]
fn validate_rejects_an_unsafe_build_dir() {
    let mut v = valid_json();
    v["packages"]["demo"]["versions"][0]["build"]["src"]["dir"] = "../etc".into();
    assert!(from_json(v).validate().is_err());
}

/// Every one of these becomes a path segment: `series` names `config/php/<series>`, a lone
/// `.` would make that the parent folder itself.
#[test]
fn validate_rejects_a_leading_dot_in_every_path_segment() {
    for series in [".", ".hidden"] {
        let mut v = valid_json();
        v["packages"]["demo"]["versions"][0]["series"] = series.into();
        assert!(from_json(v).validate().is_err(), "series {series}");
    }
    for map in ["assets", "build"] {
        let mut v = valid_json();
        let entries = &mut v["packages"]["demo"]["versions"][0][map];
        let entry = entries
            .as_object()
            .unwrap()
            .values()
            .next()
            .unwrap()
            .clone();
        entries[".key"] = entry;
        assert!(from_json(v).validate().is_err(), "{map} key");
    }
    let mut v = valid_json();
    let demo = v["packages"]["demo"].clone();
    v["packages"][".demo"] = demo;
    assert!(from_json(v).validate().is_err(), "package id");
}

#[test]
fn validate_rejects_credentials_in_a_download_url() {
    for url in [
        "https://user@example.com/demo.tar.gz",
        "https://user:secret@example.com/demo.tar.gz",
    ] {
        let mut v = valid_json();
        v["packages"]["demo"]["versions"][0]["assets"]["cli"]["url"] = url.into();
        assert!(from_json(v).validate().is_err(), "{url}");
    }
}

/// Installed versions derive their series from the version number, the installer takes the
/// manifest's: the two disagreeing means a config written where nothing reads it.
#[test]
fn validate_rejects_a_series_the_version_does_not_belong_to() {
    for series in ["1.3", "1.20", "2", "1.2.3.4"] {
        let mut v = valid_json();
        v["packages"]["demo"]["versions"][0]["series"] = series.into();
        assert!(from_json(v).validate().is_err(), "{series}");
    }
    for series in ["1", "1.2", "1.2.3"] {
        let mut v = valid_json();
        v["packages"]["demo"]["versions"][0]["series"] = series.into();
        from_json(v).validate().unwrap();
    }
}

#[test]
fn validate_rejects_duplicate_versions_and_two_defaults() {
    let mut v = valid_json();
    let dup = v["packages"]["demo"]["versions"][0].clone();
    v["packages"]["demo"]["versions"]
        .as_array_mut()
        .unwrap()
        .push(dup);
    assert!(from_json(v).validate().is_err());

    let mut v = valid_json();
    let mut other = v["packages"]["demo"]["versions"][0].clone();
    other["version"] = "1.2.4".into();
    v["packages"]["demo"]["versions"]
        .as_array_mut()
        .unwrap()
        .push(other);
    assert!(from_json(v).validate().is_err());
}

#[test]
fn validate_rejects_an_unknown_schema_version_and_an_empty_manifest() {
    let mut v = valid_json();
    v["version"] = 2.into();
    assert!(from_json(v).validate().is_err());

    let mut v = valid_json();
    v["packages"] = serde_json::json!({});
    assert!(from_json(v).validate().is_err());
}
