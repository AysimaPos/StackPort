use super::*;

fn configured(config: Option<&str>) -> Language {
    let tmp = tempfile::tempdir().unwrap();
    let pointer = tmp.path().join("app.json");
    let paths = Paths::new(tmp.path().join("root"));
    std::fs::create_dir_all(paths.config()).unwrap();
    crate::core::config::save_pointer_to(&pointer, paths.root()).unwrap();
    if let Some(text) = config {
        std::fs::write(paths.config_file(), text).unwrap();
    }
    let language = configured_language(&pointer);
    assert_eq!(paths.config_file().exists(), config.is_some(), "only read");
    language
}

#[test]
fn the_stored_language_is_read_and_anything_unreadable_means_the_default() {
    assert_eq!(configured(Some(r#"{"language":"en"}"#)), Language::En);
    assert_eq!(configured(Some(r#"{"language":"tr"}"#)), Language::Tr);
    let default = Language::from_code(&AppConfig::default().language);
    assert_eq!(configured(Some("{}")), default);
    assert_eq!(configured(Some("not json")), default);
    assert_eq!(configured(None), default);
    assert_eq!(configured_language(Path::new("/no/such/app.json")), default);
}

#[test]
fn macos_is_told_the_language_for_this_process() {
    for (language, code) in [(Language::En, "en"), (Language::Tr, "tr")] {
        announce(language);
        let languages = NSUserDefaults::standardUserDefaults()
            .stringArrayForKey(ns_string!("AppleLanguages"))
            .unwrap();
        assert_eq!(languages.firstObject().unwrap().to_string(), code);
    }
}

#[test]
fn macos_names_at_least_one_language() {
    assert!(!mac_languages().is_empty());
}

/// Without this list macOS takes the app for an English one, whatever the user speaks.
#[test]
fn the_bundle_names_both_languages() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("Info.plist");
    let info = plist::Value::from_file(file).unwrap();
    let info = info.as_dictionary().unwrap();
    let list = info.get("CFBundleLocalizations").and_then(|v| v.as_array());
    let codes: Vec<_> = list.unwrap().iter().filter_map(|v| v.as_string()).collect();
    assert_eq!(codes, ["tr", "en"]);
}
