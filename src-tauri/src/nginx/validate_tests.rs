use super::*;
use crate::core::paths::Paths;

#[test]
fn args_use_the_root_as_prefix() {
    let paths = Paths::new("/Applications/StackPort");
    assert_eq!(
        nginx_args(&paths),
        vec![
            "-p",
            "/Applications/StackPort/",
            "-c",
            "config/nginx/nginx.conf",
            "-e",
            "logs/nginx/error.log"
        ]
    );
}

#[test]
fn failing_binary_is_config_invalid_with_output() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    let fake = tmp.path().join("nginx");
    std::fs::write(
        &fake,
        "#!/bin/sh\necho 'nginx: [emerg] unknown directive' >&2\nexit 1\n",
    )
    .unwrap();
    crate::core::fsx::set_mode(&fake, 0o755).unwrap();
    let err = nginx_test(&paths, &fake).unwrap_err();
    assert_eq!(err.kind, crate::core::errors::ErrorKind::ConfigInvalid);
    assert!(err.details.unwrap().contains("unknown directive"));
    let hint = err.hint.unwrap();
    assert!(hint.contains("custom/http.conf"), "{hint}");
    // Item 14: every hint this module produces starts by telling the user the offending line is
    // in the output pane. `contains("custom/http.conf")` alone cannot see that — the duplicate
    // hints carry that path too — so the half that is actually about *this* hint is pinned here.
    assert!(hint.contains("Hatalı satır"), "{hint}");
    let ok = tmp.path().join("nginx-ok");
    std::fs::write(&ok, "#!/bin/sh\necho 'syntax is ok' >&2\n").unwrap();
    crate::core::fsx::set_mode(&ok, 0o755).unwrap();
    assert!(nginx_test(&paths, &ok).unwrap().contains("syntax is ok"));
}

#[test]
fn a_duplicate_directive_points_at_the_settings_form() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    let fake = tmp.path().join("nginx");
    std::fs::write(
        &fake,
        "#!/bin/sh\necho 'nginx: [emerg] \"client_max_body_size\" directive is duplicate in /x/config/nginx/custom/http.conf:1' >&2\nexit 1\n",
    )
    .unwrap();
    crate::core::fsx::set_mode(&fake, 0o755).unwrap();
    let err = nginx_test(&paths, &fake).unwrap_err();
    assert_eq!(err.kind, crate::core::errors::ErrorKind::ConfigInvalid);
    assert!(
        err.hint.unwrap().contains("formu kullan"),
        "a duplicate directive must be pointed back at the nginx.conf form"
    );
}

#[test]
fn test_conf_passes_the_candidate_path_to_nginx() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    let fake = tmp.path().join("nginx");
    std::fs::write(
        &fake,
        "#!/bin/sh\necho \"$@\" > \"$(dirname \"$0\")/args.txt\"\necho 'syntax is ok' >&2\n",
    )
    .unwrap();
    crate::core::fsx::set_mode(&fake, 0o755).unwrap();
    let candidate = tmp.path().join("cand.conf");
    let out = nginx_test_conf(&paths, &fake, &candidate).unwrap();
    assert!(out.contains("syntax is ok"));
    let args = std::fs::read_to_string(tmp.path().join("args.txt")).unwrap();
    assert!(args.contains(&format!("-c {}", candidate.display())));
    assert!(args.contains(&format!("-p {}/", tmp.path().display())));
    assert!(args.trim_end().ends_with("-t"));
}

/// The four directives the form really owns keep the sentence that sends the user back to
/// it — repeating one there is a mistake with a one-click cure.
#[test]
fn a_managed_directive_keeps_the_existing_hint() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    let fake = tmp.path().join("nginx");
    std::fs::write(
        &fake,
        "#!/bin/sh\necho 'nginx: [emerg] \"client_max_body_size\" directive is duplicate in /x/config/nginx/custom/http.conf:3' >&2\nexit 1\n",
    )
    .unwrap();
    crate::core::fsx::set_mode(&fake, 0o755).unwrap();

    let hint = nginx_test(&paths, &fake).unwrap_err().hint.unwrap();

    assert!(hint.contains("formu kullan"), "{hint}");
    assert!(
        hint.contains("custom/http.conf:3"),
        "the offending line travels with it: {hint}"
    );
}

/// A directive the form does **not** manage got the same "use the form" sentence, which sends
/// the user to a page that cannot possibly hold it. It gets the truthful message instead.
#[test]
fn an_unmanaged_duplicate_gets_the_second_message_and_names_the_line() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    std::fs::create_dir_all(paths.nginx_config_dir()).unwrap();
    // The generated file really does carry this directive, which is what the message claims.
    std::fs::write(
        paths.nginx_config_dir().join("nginx.conf"),
        "http {\n    server_tokens off;\n}\n",
    )
    .unwrap();
    let fake = tmp.path().join("nginx");
    std::fs::write(
        &fake,
        "#!/bin/sh\necho 'nginx: [emerg] \"server_tokens\" directive is duplicate in /x/config/nginx/custom/http.conf:7' >&2\nexit 1\n",
    )
    .unwrap();
    crate::core::fsx::set_mode(&fake, 0o755).unwrap();

    let hint = nginx_test(&paths, &fake).unwrap_err().hint.unwrap();

    assert!(
        hint.starts_with("Bu direktif üretilen nginx.conf'ta da var"),
        "{hint}"
    );
    assert!(!hint.contains("formu kullan"), "{hint}");
    assert!(hint.contains("custom/http.conf:7"), "{hint}");
}

/// The third case (fix round 1, M4): the directive is duplicated **inside** the user's own
/// file and is nowhere in the generated `nginx.conf`. Telling them it is also in the
/// generated file would be a statement they can check and find false.
#[test]
fn a_duplicate_that_is_only_in_the_user_file_does_not_claim_the_generated_one_has_it() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    std::fs::create_dir_all(paths.nginx_config_dir()).unwrap();
    std::fs::write(
        paths.nginx_config_dir().join("nginx.conf"),
        "http {\n    gzip on;\n}\n",
    )
    .unwrap();
    let fake = tmp.path().join("nginx");
    std::fs::write(
        &fake,
        "#!/bin/sh\necho 'nginx: [emerg] \"proxy_read_timeout\" directive is duplicate in /x/config/nginx/custom/http.conf:9' >&2\nexit 1\n",
    )
    .unwrap();
    crate::core::fsx::set_mode(&fake, 0o755).unwrap();

    let hint = nginx_test(&paths, &fake).unwrap_err().hint.unwrap();

    assert!(
        hint.starts_with("Bu yönerge custom/http.conf içinde iki kez geçiyor"),
        "{hint}"
    );
    assert!(!hint.contains("üretilen nginx.conf'ta da var"), "{hint}");
    assert!(hint.contains("custom/http.conf:9"), "{hint}");
}
