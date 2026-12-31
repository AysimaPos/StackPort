use super::*;
use crate::core::config::AppConfig;
use crate::services::traits::InstalledVersion;
use std::process::Command;

// --- M5: shell-safe quoting (`shell_quote` itself now lives in `core::shellquote`) ---

#[test]
fn dquote_escape_escapes_backslash_double_quote_dollar_and_backtick_only() {
    assert_eq!(dquote_escape(Path::new("plain/path")), "plain/path");
    let dangerous = Path::new("a\"b$c`d\\e");
    assert_eq!(dquote_escape(dangerous), r#"a\"b\$c\`d\\e"#);
}

/// Same round-trip discipline as `shell_quote`, but for values spliced into a template's own
/// `"…"` (`mysql-client.sh.j2`, `php-version.sh.j2`, `php.sh.j2`) rather than replacing it.
#[test]
fn dquote_escape_round_trips_through_the_shells_own_double_quote_parsing() {
    for raw in [
        "/plain/path",
        "has$dollar",
        "has`backtick",
        "has\"quote",
        "has\\backslash",
    ] {
        let escaped = dquote_escape(Path::new(raw));
        let out = Command::new("sh")
            .arg("-c")
            .arg(format!("printf %s \"{escaped}\""))
            .output()
            .unwrap();
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            raw,
            "escaped form was: {escaped}"
        );
    }
}

/// M5: `composer_home` is the user's own `$HOME/.composer` — StackPort never validated it, and
/// a space, `$`, a backtick and a single quote all landing in one path must neither corrupt the
/// rendered shim nor let the value be reinterpreted by the shell.
#[test]
fn composer_shim_is_shell_safe_for_a_composer_home_with_space_dollar_backtick_and_quote() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let phar = paths.composer_phar("2.10.3");
    let composer_home = tmp.path().join("weird $HOME `cmd` it's mine");
    std::fs::create_dir_all(&composer_home).unwrap();

    render_composer_shim(&paths, &phar, &composer_home).unwrap();

    let shim = paths.bin().join("composer");
    let body = std::fs::read_to_string(&shim).unwrap();

    let syntax = Command::new("sh").arg("-n").arg(&shim).status().unwrap();
    assert!(
        syntax.success(),
        "sh -n rejected the rendered shim:\n{body}"
    );

    let line = body
        .lines()
        .find(|l| l.starts_with("export COMPOSER_HOME="))
        .unwrap_or_else(|| panic!("no COMPOSER_HOME line in:\n{body}"));
    let roundtrip = Command::new("sh")
        .arg("-c")
        .arg(format!("{line}\nprintf %s \"$COMPOSER_HOME\""))
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&roundtrip.stdout),
        composer_home.display().to_string(),
        "COMPOSER_HOME must round-trip exactly through the shell's own parsing"
    );
}

/// M5, "other shim templates": `mysql-client.sh.j2` still wraps its interpolation in the
/// template's own `"…"`; `dquote_escape` must keep that syntactically valid AND semantically
/// correct for a basedir carrying the characters StackPort's root does not reject (`$`, a
/// backtick, a double quote). The quote count in the fixture is deliberately ODD: an EVEN
/// number of unescaped quotes can still leave the file "valid" to `sh -n` (the quoting just
/// shifts, as a first version of this test discovered the hard way — it still passed with
/// `dquote_escape` stubbed to a no-op), so only an odd count reliably unbalances it.
#[test]
fn mysql_shim_is_shell_safe_for_a_basedir_with_dollar_backtick_and_quote() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let basedir = tmp.path().join("Stack$Port`cmd`\"");
    let cnf = paths.mysql_cnf("8.4");

    render_mysql_shims(&paths, &basedir, &cnf).unwrap();

    let shim = paths.bin().join("mysqldump");
    let body = std::fs::read_to_string(&shim).unwrap();
    let status = Command::new("sh").arg("-n").arg(&shim).status().unwrap();
    assert!(
        status.success(),
        "sh -n rejected the rendered shim:\n{body}"
    );

    // Syntax alone is not proof of correctness — run the exec line as `printf` instead of
    // `exec` and check the first argument is exactly the intended path, not a corrupted one.
    let exec_line = body
        .lines()
        .find(|l| l.starts_with("exec "))
        .unwrap_or_else(|| panic!("no exec line in:\n{body}"));
    let as_printf = exec_line.replacen("exec ", "printf '%s\\n' ", 1);
    let out = Command::new("sh")
        .arg("-c")
        .arg(&as_printf)
        .output()
        .unwrap();
    let expected = format!("{}/bin/mysqldump", basedir.display());
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).lines().next(),
        Some(expected.as_str())
    );
}

/// M5, "other shim templates": `php-version.sh.j2` / `php.sh.j2` wrap `ROOT="{{ root }}"` in
/// the template's own quotes; a StackPort root containing `$`, a backtick or a double quote
/// (whitespace is already rejected by `setup::validate_root`) must not break that. Odd quote
/// count in the fixture for the same reason as the mysql shim test above.
#[test]
fn php_shims_are_shell_safe_for_a_root_with_dollar_backtick_and_quote() {
    let tmp = tempfile::tempdir().unwrap();
    let dangerous_root = tmp.path().join("Stack$Port`cmd`\"");
    std::fs::create_dir_all(&dangerous_root).unwrap();
    let paths = Paths::new(&dangerous_root);
    paths.ensure_layout().unwrap();
    let config = AppConfig {
        default_php: Some("8.4".into()),
        ..AppConfig::default()
    };
    let installed = vec![InstalledVersion {
        id: "php".into(),
        version: "8.4.24".into(),
        series: Some("8.4".into()),
        path: paths.service_dir("php", "8.4.24"),
    }];

    render_shims(&paths, &config, &installed).unwrap();

    let mut bodies = Vec::new();
    for name in ["php", "php84"] {
        let shim = paths.bin().join(name);
        let body = std::fs::read_to_string(&shim).unwrap();
        let status = Command::new("sh").arg("-n").arg(&shim).status().unwrap();
        assert!(status.success(), "{name}: sh -n rejected:\n{body}");
        bodies.push(body);
    }

    // Syntax alone is not proof of correctness — round-trip ROOT through the shell's own
    // parsing, same discipline as the composer COMPOSER_HOME check above.
    let root_line = bodies[0]
        .lines()
        .find(|l| l.starts_with("ROOT="))
        .unwrap_or_else(|| panic!("no ROOT= line in:\n{}", bodies[0]));
    let out = Command::new("sh")
        .arg("-c")
        .arg(format!("{root_line}\nprintf %s \"$ROOT\""))
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        dangerous_root.display().to_string()
    );
}

/// M5, "other shim templates" (Node variant): `node.sh.j2` / `node-tool.sh.j2` also wrap their
/// interpolation in the template's own `"…"`, so `dquote_escape` is exactly as load-bearing here
/// as it is for the mysql shim above — a raw `display()` would pass every other Node test
/// (`services::node`'s suite never uses a dangerous install directory). Odd quote count in the
/// fixture for the same reason as the mysql/php shim tests above.
#[test]
fn node_shims_are_shell_safe_for_an_install_dir_with_dollar_backtick_and_quote() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let install_dir = tmp.path().join("no\"de $HOME `id`");

    render_node_shims(&paths, &install_dir).unwrap();

    let shim = paths.bin().join("npm");
    let body = std::fs::read_to_string(&shim).unwrap();
    let status = Command::new("sh").arg("-n").arg(&shim).status().unwrap();
    assert!(
        status.success(),
        "sh -n rejected the rendered shim:\n{body}"
    );

    // Syntax alone is not proof of correctness — run the exec line as `printf` instead of
    // `exec` and check both arguments come back exactly as intended, not corrupted.
    let exec_line = body
        .lines()
        .find(|l| l.starts_with("exec "))
        .unwrap_or_else(|| panic!("no exec line in:\n{body}"));
    let as_printf = exec_line.replacen("exec ", "printf '%s\\n' ", 1);
    let out = Command::new("sh")
        .arg("-c")
        .arg(&as_printf)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let mut lines = stdout.lines();
    let expected_node = install_dir.join("bin/node").display().to_string();
    let expected_script = install_dir
        .join("lib/node_modules/npm/bin/npm-cli.js")
        .display()
        .to_string();
    assert_eq!(lines.next(), Some(expected_node.as_str()));
    assert_eq!(lines.next(), Some(expected_script.as_str()));
}
