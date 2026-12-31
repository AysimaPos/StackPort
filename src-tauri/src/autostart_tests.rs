use super::*;

/// The real bundle's executable is **lowercase** `stackport` — the crate's name
/// (`src-tauri/Cargo.toml`), which is what `tauri-bundler` copies into
/// `StackPort.app/Contents/MacOS/` and what `auto-launch` therefore writes into the plist
/// (review I1). These are the bytes the app really produces, not the ones it was assumed to.
pub(super) const OURS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
  <key>Label</key><string>StackPort</string>
  <key>ProgramArguments</key><array>
    <string>/Applications/StackPort.app/Contents/MacOS/stackport</string>
    <string>--hidden</string>
  </array>
  <key>RunAtLoad</key><true/>
</dict></plist>
"#;

/// The same plist with the product's own spelling. APFS is case-insensitive by default, so a
/// bundle whose executable was copied as `StackPort` names the very same file; both spellings
/// are ours, and nothing else in `MacOS/` is.
const OURS_CAPITALISED: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
  <key>Label</key><string>StackPort</string>
  <key>ProgramArguments</key><array>
    <string>/Applications/StackPort.app/Contents/MacOS/StackPort</string>
    <string>--hidden</string>
  </array>
  <key>RunAtLoad</key><true/>
</dict></plist>
"#;

pub(super) const BY_IDENTIFIER: &str =
    r#"<plist><dict><key>Label</key><string>com.aysimapos.stackport</string></dict></plist>"#;

pub(super) const FOREIGN: &str = r#"<plist><dict>
  <key>Label</key><string>com.example.updater</string>
  <key>ProgramArguments</key><array><string>/Applications/Example.app/Contents/MacOS/Example</string></array>
</dict></plist>"#;

#[test]
fn a_plist_is_ours_when_it_names_our_identifier_or_our_executable() {
    let id = crate::core::paths::APP_IDENTIFIER;
    assert!(is_stackport_agent(OURS, id, EXE_MARKER));
    assert!(is_stackport_agent(OURS_CAPITALISED, id, EXE_MARKER));
    assert!(is_stackport_agent(BY_IDENTIFIER, id, EXE_MARKER));
    assert!(!is_stackport_agent(FOREIGN, id, EXE_MARKER));
    assert!(!is_stackport_agent("", id, EXE_MARKER));
}

#[test]
fn stackport_agents_finds_ours_and_skips_everything_else() {
    let home = tempfile::tempdir().unwrap();
    let dir = launch_agents_dir(home.path());
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("StackPort.plist"), OURS).unwrap();
    std::fs::write(dir.join("com.example.updater.plist"), FOREIGN).unwrap();
    std::fs::write(dir.join("notes.txt"), OURS).unwrap();

    let found = stackport_agents(home.path(), crate::core::paths::APP_IDENTIFIER, EXE_MARKER);

    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].ends_with("StackPort.plist"));
}

#[test]
fn the_hidden_flag_is_the_one_the_window_rule_looks_for() {
    assert_eq!(HIDDEN_FLAG, "--hidden");
}

#[test]
fn the_login_item_state_serialises_for_the_settings_page() {
    let json = serde_json::to_value(LoginItemState {
        supported: false,
        enabled: false,
        reason: Some(DEBUG_REASON.into()),
    })
    .unwrap();
    assert_eq!(json["supported"], false);
    assert_eq!(json["enabled"], false);
    assert!(json["reason"].as_str().unwrap().contains("Geliştirme"));
}

// --- Fix round 1, F3: structural (not substring) plist matching -------------------------------

/// The exact bytes `auto-launch` 0.5.0's `enable()` writes (`src/macos.rs`, read from the vendored
/// source of the pinned version): the `Label` is the product name `StackPort` and the args are
/// the bundled exe path — `Contents/MacOS/stackport`, the crate's binary name — followed by
/// `--hidden`.
const AUTO_LAUNCH_WRITES: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n  <dict>\n  <key>Label</key>\n  <string>StackPort</string>\n  <key>ProgramArguments</key>\n  <array><string>/Applications/StackPort.app/Contents/MacOS/stackport</string><string>--hidden</string></array>\n  <key>RunAtLoad</key>\n  <true/>\n  </dict>\n</plist>";

#[test]
fn the_plist_auto_launch_writes_is_ours() {
    let id = crate::core::paths::APP_IDENTIFIER;
    assert!(is_stackport_agent(AUTO_LAUNCH_WRITES, id, EXE_MARKER));
}

#[test]
fn a_label_equal_to_the_identifier_is_ours() {
    let plist = r#"<plist version="1.0"><dict>
      <key>Label</key><string>com.aysimapos.stackport</string>
      <key>ProgramArguments</key><array><string>/usr/bin/true</string></array>
    </dict></plist>"#;
    assert!(is_stackport_agent(
        plist,
        crate::core::paths::APP_IDENTIFIER,
        EXE_MARKER
    ));
}

#[test]
fn a_foreign_agent_that_only_mentions_the_marker_is_not_ours() {
    let id = crate::core::paths::APP_IDENTIFIER;
    let marker = "/Applications/StackPort.app/Contents/MacOS/";

    let watch_paths = format!(
        r#"<plist version="1.0"><dict>
          <key>Label</key><string>com.example.watcher</string>
          <key>ProgramArguments</key><array><string>/usr/bin/true</string></array>
          <key>WatchPaths</key><array><string>{marker}</string></array>
        </dict></plist>"#
    );
    let env_vars = format!(
        r#"<plist version="1.0"><dict>
          <key>Label</key><string>com.example.env</string>
          <key>ProgramArguments</key><array><string>/usr/bin/true</string></array>
          <key>EnvironmentVariables</key><dict><key>REF</key><string>{marker}</string></dict>
        </dict></plist>"#
    );
    let xml_comment = format!(
        r#"<plist version="1.0"><dict>
          <!-- {marker} -->
          <key>Label</key><string>com.example.commented</string>
          <key>ProgramArguments</key><array><string>/usr/bin/true</string></array>
        </dict></plist>"#
    );
    let second_program_argument = format!(
        r#"<plist version="1.0"><dict>
          <key>Label</key><string>com.example.second</string>
          <key>ProgramArguments</key><array>
            <string>/usr/bin/true</string>
            <string>{marker}StackPort</string>
          </array>
        </dict></plist>"#
    );
    let label_superstring = r#"<plist version="1.0"><dict>
          <key>Label</key><string>com.aysimapos.stackport.helper</string>
          <key>ProgramArguments</key><array><string>/usr/bin/true</string></array>
        </dict></plist>"#
        .to_string();

    for (name, plist) in [
        ("WatchPaths", &watch_paths),
        ("EnvironmentVariables", &env_vars),
        ("XML comment", &xml_comment),
        ("second ProgramArguments element", &second_program_argument),
        ("Label superstring", &label_superstring),
    ] {
        assert!(
            !is_stackport_agent(plist, id, EXE_MARKER),
            "{name} must not be recognised as ours:\n{plist}"
        );
    }
}

#[test]
fn garbage_and_non_dictionary_plists_are_not_ours() {
    let id = crate::core::paths::APP_IDENTIFIER;
    assert!(!is_stackport_agent(
        "not a plist at all {{{",
        id,
        EXE_MARKER
    ));
    assert!(!is_stackport_agent(
        r#"<plist version="1.0"><array><string>/Applications/StackPort.app/Contents/MacOS/StackPort</string></array></plist>"#,
        id,
        EXE_MARKER
    ));
    assert!(!is_stackport_agent(
        r#"<plist version="1.0"><string>StackPort</string></plist>"#,
        id,
        EXE_MARKER
    ));
}

// --- Plan 07, Task 3 --------------------------------------------------------------------------

/// A LaunchAgent may be a **binary** plist (`bplist00`) — `plist` writes one on request, and a
/// user's own tooling may well have. `read_to_string` refused it as invalid UTF-8, so our own
/// agent in that form was invisible to the sweep and would have survived an uninstall that
/// reported itself finished.
#[test]
fn a_binary_plist_agent_is_matched_by_its_program_path() {
    let home = tempfile::tempdir().unwrap();
    let dir = launch_agents_dir(home.path());
    std::fs::create_dir_all(&dir).unwrap();
    let mut dict = plist::Dictionary::new();
    dict.insert("Label".into(), plist::Value::String("StackPort".into()));
    dict.insert(
        "ProgramArguments".into(),
        plist::Value::Array(vec![
            plist::Value::String(format!("/Applications/{EXE_MARKER}{EXE_NAME}")),
            plist::Value::String(HIDDEN_FLAG.into()),
        ]),
    );
    let path = dir.join("StackPort.plist");
    plist::Value::Dictionary(dict)
        .to_file_binary(&path)
        .unwrap();
    assert!(
        std::fs::read_to_string(&path).is_err(),
        "the fixture has to really be binary, or it proves nothing"
    );

    let found = stackport_agents(home.path(), crate::core::paths::APP_IDENTIFIER, EXE_MARKER);

    assert_eq!(found, vec![path]);
}

/// `auto-launch` writes the **product name** into `Label`, so "StackPort" is not a name only we
/// use: a second copy of the app (`StackPort 2.app`) writes exactly the same one. Widening the
/// Label rule to catch a renamed bundle would therefore make every such agent ours to delete, so
/// the rule stays on our bundle identifier and on the program path (triage row 92).
#[test]
fn a_renamed_bundle_is_not_matched_by_the_label_rule() {
    let renamed = r#"<plist version="1.0"><dict>
      <key>Label</key><string>StackPort</string>
      <key>ProgramArguments</key><array>
        <string>/Applications/StackPort 2.app/Contents/MacOS/stackport</string>
        <string>--hidden</string>
      </array>
    </dict></plist>"#;

    assert!(!is_stackport_agent(
        renamed,
        crate::core::paths::APP_IDENTIFIER,
        EXE_MARKER
    ));
}
