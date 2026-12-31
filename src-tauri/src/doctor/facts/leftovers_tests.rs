use super::*;

#[test]
fn only_started_homebrew_services_we_care_about_count() {
    let json = r#"[
      {"name":"nginx","status":"started","user":"h","file":"/opt/homebrew/x"},
      {"name":"mysql@8.0","status":"started","user":"h","file":"/opt/homebrew/y"},
      {"name":"dnsmasq","status":"none","user":null,"file":"/opt/homebrew/z"},
      {"name":"redis","status":"started","user":"h","file":"/opt/homebrew/r"}
    ]"#;
    let found = brew_leftovers(json);
    let names: Vec<&str> = found.iter().map(|l| l.detail.as_str()).collect();
    assert_eq!(found.len(), 2, "{names:?}");
    assert!(found.iter().any(|l| l.detail.contains("nginx")));
    assert!(found.iter().any(|l| l.detail.contains("mysql@8.0")));
    assert!(found.iter().all(|l| l.tool == "Homebrew"));
    assert_eq!(
        found[0].command.as_deref(),
        Some("brew services stop nginx"),
        "the user runs it, not StackPort"
    );
}

#[test]
fn unparseable_brew_output_means_no_information_not_a_failure() {
    assert!(brew_leftovers("").is_empty());
    assert!(brew_leftovers("[]").is_empty());
    assert!(brew_leftovers("Error: something").is_empty());
    assert!(
        brew_leftovers(r#"[{"status":"started"}]"#).is_empty(),
        "no name"
    );
}

#[test]
fn leftovers_are_found_by_path_and_come_with_the_command_to_remove_them() {
    let home = tempfile::tempdir().unwrap();
    let system = tempfile::tempdir().unwrap();
    assert!(leftover_paths(home.path(), system.path()).is_empty());

    std::fs::create_dir_all(home.path().join("Library/FlyEnv")).unwrap();
    std::fs::create_dir_all(system.path().join("Applications/Herd.app")).unwrap();
    std::fs::create_dir_all(system.path().join("Library/LaunchDaemons")).unwrap();
    std::fs::write(
        system
            .path()
            .join("Library/LaunchDaemons/com.flyenv.helper.plist"),
        "x",
    )
    .unwrap();

    let found = leftover_paths(home.path(), system.path());

    assert_eq!(found.len(), 3, "{found:?}");
    assert!(found.iter().any(|l| l.tool == "Herd"));
    let flyenv: Vec<&Leftover> = found.iter().filter(|l| l.tool == "FlyEnv").collect();
    assert_eq!(flyenv.len(), 2);
    assert!(flyenv
        .iter()
        .any(|l| l.command.as_deref().unwrap_or("").contains("rm -rf")));
    assert!(
        flyenv.iter().any(|l| l
            .command
            .as_deref()
            .unwrap_or("")
            .contains("launchctl bootout")),
        "the root daemon needs sudo — shown, never run"
    );
}

/// The `rm -rf` line is never run by StackPort, but it is presented for the user to paste into
/// a shell: an unquoted space turns `rm -rf /Users/John Doe/Library/FlyEnv` into a recursive
/// delete of `/Users/John` (fix round 1, I3).
#[test]
fn leftover_commands_quote_the_path() {
    let base = tempfile::tempdir().unwrap();
    let home = base.path().join("Jo hn's Home");
    std::fs::create_dir_all(home.join("Library/FlyEnv")).unwrap();
    let system = base.path().join("sy stem");
    std::fs::create_dir_all(system.join("Library/LaunchDaemons")).unwrap();
    std::fs::write(
        system.join("Library/LaunchDaemons/com.flyenv.helper.plist"),
        "x",
    )
    .unwrap();

    let found = leftover_paths(&home, &system);
    let commands: Vec<&str> = found.iter().filter_map(|l| l.command.as_deref()).collect();
    assert_eq!(commands.len(), 2, "{found:?}");
    for command in &commands {
        // The path is the last argument of an `rm`; it has to arrive single-quoted, or the
        // shell splits it on the space.
        assert!(
            command.contains("rm -rf '") || command.contains("sudo rm '"),
            "the path is not single-quoted: {command}"
        );
        assert!(
            command.ends_with('\''),
            "the quote is not closed: {command}"
        );
    }
    let rm = commands
        .iter()
        .find(|c| c.starts_with("rm -rf "))
        .expect("the home leftover carries an rm -rf");
    assert_eq!(
        *rm,
        format!(
            "rm -rf '{}/Jo hn'\\''s Home/Library/FlyEnv'",
            base.path().display()
        ),
        "single-quoted, with the embedded quote escaped the POSIX way"
    );
    assert!(
        commands.iter().any(|c| c.contains("sudo rm '")),
        "the root LaunchDaemon path is quoted too: {commands:?}"
    );
}

/// A path with nothing shell-special stays bare, exactly like `shell::shims::shell_quote`.
#[test]
fn a_safe_path_is_not_wrapped_in_quotes() {
    let base = tempfile::tempdir().unwrap();
    let home = base.path().join("plain-home_1");
    std::fs::create_dir_all(home.join("Library/FlyEnv")).unwrap();
    let found = leftover_paths(&home, base.path().join("nothing").as_path());
    assert_eq!(
        found[0].command.as_deref(),
        Some(format!("rm -rf {}/Library/FlyEnv", home.display()).as_str())
    );
}

/// Review M8: an app-bundle row carried `command: None`, and `link_for(Leftover)` is `None` too
/// — the one finding class in the whole doctor that led nowhere, against spec §4.11. StackPort
/// still never deletes another tool's files, so the row reveals the bundle in Finder instead of
/// offering to remove it.
#[test]
fn an_app_bundle_leftover_leads_to_finder() {
    let system = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(system.path().join("Applications/ServBay")).unwrap();

    let found = leftover_paths(tempfile::tempdir().unwrap().path(), system.path());

    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(
        found[0].command.as_deref(),
        Some(format!("open -R {}/Applications/ServBay", system.path().display()).as_str())
    );
}

/// The same quoting rule as the `rm -rf` lines: the user pastes this into a shell.
#[test]
fn the_reveal_command_quotes_the_bundle_path() {
    let base = tempfile::tempdir().unwrap();
    let system = base.path().join("sy stem");
    std::fs::create_dir_all(system.join("Applications/MAMP")).unwrap();

    let found = leftover_paths(base.path().join("nothing").as_path(), &system);

    let command = found[0].command.as_deref().unwrap_or_default();
    assert!(command.starts_with("open -R '"), "{command}");
    assert!(command.ends_with("/Applications/MAMP'"), "{command}");
}

/// Triage row 79: the formula name is spliced into a line the user pastes into a shell. Every
/// other command this module builds goes through `shell_quote`; this one did not, so a name
/// like `nginx; rm -rf ~` (whatever `brew services list --json` happens to print) would be two
/// commands by the time the user ran it.
#[test]
fn a_brew_formula_name_is_quoted_like_every_other_command_this_module_builds() {
    let json =
        r#"[{"name":"php@8.4 x;rm -rf ~","status":"started","user":"h","file":"/opt/homebrew/p"}]"#;
    let found = brew_leftovers(json);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(
        found[0].command.as_deref(),
        Some(r"brew services stop 'php@8.4 x;rm -rf ~'")
    );
}
