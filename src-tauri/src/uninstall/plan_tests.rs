use super::*;
use std::path::{Path, PathBuf};

/// A home that exists nowhere near any test's temp directory: `plausible_root` is purely
/// lexical, so a literal is honest here and no test ever reads the real `$HOME`.
const HOME: &str = "/Users/h";

fn facts() -> UninstallFacts {
    UninstallFacts {
        root: PathBuf::from("/Applications/StackPort"),
        running_services: vec!["nginx".into(), "mysql-8.4".into()],
        resolver_tlds: vec!["test".into()],
        ca_present: true,
        firefox_policy: true,
        login_item_enabled: true,
        path_files: vec!["/Users/h/.zshrc".into()],
        app_support: PathBuf::from("/Users/h/Library/Application Support/com.aysimapos.stackport"),
        app_logs: PathBuf::from("/Users/h/Library/Logs/com.aysimapos.stackport"),
        www_entries: 2,
    }
}

fn ids(steps: &[UninstallStep]) -> Vec<StepId> {
    steps.iter().map(|s| s.id).collect()
}

#[test]
fn a_full_machine_plans_every_step_in_the_spec_order() {
    let steps = plan(&facts(), &UninstallOptions::default());
    assert_eq!(
        ids(&steps),
        vec![
            StepId::StopServices,
            StepId::RemoveResolvers,
            StepId::UntrustCa,
            StepId::RemoveFirefoxPolicy,
            StepId::DisableLoginItem,
            StepId::RemovePathBlock,
            StepId::RemoveRoot,
            StepId::RemoveAppSupport,
            StepId::RemoveAppLogs,
        ]
    );
    let resolvers = steps
        .iter()
        .find(|s| s.id == StepId::RemoveResolvers)
        .unwrap();
    assert!(
        resolvers.needs_admin,
        "removing /etc/resolver asks for a password"
    );
    assert!(resolvers.detail.contains("test"));
    assert!(steps.iter().filter(|s| s.needs_admin).count() == 1);
    assert!(steps
        .iter()
        .all(|s| !s.title.is_empty() && !s.detail.is_empty()));
}

#[test]
fn a_step_with_nothing_to_do_is_not_planned() {
    let bare = UninstallFacts {
        running_services: Vec::new(),
        resolver_tlds: Vec::new(),
        ca_present: false,
        firefox_policy: false,
        login_item_enabled: false,
        path_files: Vec::new(),
        ..facts()
    };
    assert_eq!(
        ids(&plan(&bare, &UninstallOptions::default())),
        vec![
            StepId::StopServices,
            StepId::RemoveRoot,
            StepId::RemoveAppSupport,
            StepId::RemoveAppLogs
        ],
        "the root, StackPort's own files and the stop sweep are always planned"
    );
}

/// Review M5: `RemoveAppSupport` deletes `app.json`, the pointer that tells StackPort where its
/// root is. Planned *before* the root removal, a `RemoveRoot` that fails left a full root the
/// app could no longer find — no retry, no plan, `not_configured` everywhere. So the pointer is
/// removed last, and only once the root is really gone.
#[test]
fn stackports_own_directories_are_removed_after_the_root_not_before() {
    let steps = plan(&facts(), &UninstallOptions::default());
    let ids = ids(&steps);
    let root = ids.iter().position(|id| *id == StepId::RemoveRoot).unwrap();
    let support = ids
        .iter()
        .position(|id| *id == StepId::RemoveAppSupport)
        .unwrap();
    let logs = ids
        .iter()
        .position(|id| *id == StepId::RemoveAppLogs)
        .unwrap();

    assert!(root < support, "{ids:?}");
    assert!(support < logs, "{ids:?}");
    assert_eq!(*ids.last().unwrap(), StepId::RemoveAppLogs, "{ids:?}");
}

#[test]
fn stop_services_is_always_planned() {
    // The confirm dialog is read before anything happens, and a service can start inside that
    // window (boot, an install job finishing, the Services page). A plan that omits the stop
    // would then unlink binaries, sockets and MySQL data under a live daemon, so this step is
    // planned like RemoveRoot is: unconditionally.
    let idle = UninstallFacts {
        running_services: Vec::new(),
        ..facts()
    };
    let steps = plan(&idle, &UninstallOptions::default());
    let stop = steps.first().unwrap();
    assert_eq!(stop.id, StepId::StopServices);
    assert_eq!(stop.detail, "çalışan servis yok");
    assert!(stop.optional);

    let busy = plan(&facts(), &UninstallOptions::default());
    assert_eq!(busy.first().unwrap().detail, "nginx, mysql-8.4");
}

#[test]
fn everything_but_the_root_removal_is_optional() {
    let steps = plan(&facts(), &UninstallOptions::default());
    for step in &steps {
        assert_eq!(
            step.optional,
            step.id != StepId::RemoveRoot,
            "{:?} optional flag",
            step.id
        );
    }
}

#[test]
fn the_root_step_says_whether_www_survives() {
    let keep = plan(&facts(), &UninstallOptions::default());
    let step = keep.iter().find(|s| s.id == StepId::RemoveRoot).unwrap();
    assert!(step.detail.contains("www"), "{}", step.detail);
    assert!(step.detail.contains("korunur"), "{}", step.detail);

    let wipe = plan(
        &facts(),
        &UninstallOptions {
            keep_www: false,
            confirmation: CONFIRM_PHRASE.into(),
        },
    );
    let step = wipe.iter().find(|s| s.id == StepId::RemoveRoot).unwrap();
    assert!(step.detail.contains("2 proje"), "{}", step.detail);
    assert!(!step.detail.contains("korunur"), "{}", step.detail);
}

#[test]
fn deleting_the_projects_needs_the_typed_confirmation() {
    assert!(validate_options(&UninstallOptions::default()).is_ok());
    assert!(validate_options(&UninstallOptions {
        keep_www: true,
        confirmation: String::new()
    })
    .is_ok());

    for wrong in ["sil", "stackport", "STACKPORT", "Stack Port", ""] {
        let err = validate_options(&UninstallOptions {
            keep_www: false,
            confirmation: wrong.into(),
        })
        .unwrap_err();
        assert_eq!(
            err.kind,
            crate::core::errors::ErrorKind::InvalidInput,
            "{wrong:?}"
        );
        assert!(err.message.contains(CONFIRM_PHRASE), "{}", err.message);
    }

    // Trimmed, not loosened: surrounding whitespace is forgiven, the spelling is not.
    for forgiven in ["StackPort ", " StackPort", "  StackPort  ", "\tStackPort\n"] {
        assert!(
            validate_options(&UninstallOptions {
                keep_www: false,
                confirmation: forgiven.into(),
            })
            .is_ok(),
            "{forgiven:?} is the phrase with whitespace around it"
        );
    }
}

#[test]
fn a_root_that_is_not_plausibly_ours_is_never_emptied() {
    // The path always comes from RuntimeCtx, but the setup wizard's folder picker reaches every
    // one of these, so this is not only a corrupted-app.json guard.
    let home = Path::new(HOME);
    for bad in ["/", "/Users", "/Applications", "/tmp", "relative/path"] {
        assert!(
            root_entries_to_remove(Path::new(bad), true).is_empty(),
            "{bad} must never be enumerated"
        );
        assert!(
            root_entries_to_remove(Path::new(bad), false).is_empty(),
            "{bad}"
        );
        assert!(!plausible_root(Path::new(bad), home), "{bad}");
    }
    // The home directory itself, and every ancestor of it, are out — a user who picked `$HOME`
    // in the wizard has a root that passes every lexical shape test.
    assert!(!plausible_root(Path::new(HOME), home), "home itself");
    assert!(
        !plausible_root(Path::new("/Users/h/"), home),
        "a trailing slash is the same directory"
    );
    assert!(!plausible_root(Path::new("/Users"), home), "an ancestor");

    assert!(plausible_root(Path::new("/Applications/StackPort"), home));
    assert!(plausible_root(Path::new("/Users/h/StackPort"), home));
    assert!(
        plausible_root(Path::new("/Volumes/Disk/StackPort"), home),
        "an external volume is legitimate; the layout check is what vets it"
    );
    assert!(!plausible_root(Path::new("StackPort"), home));
}

#[test]
fn www_is_the_only_thing_kept_and_only_when_asked() {
    let tmp = tempfile::tempdir().unwrap();
    for dir in ["www", "services", "config", "data", "logs", "run", "bin"] {
        std::fs::create_dir_all(tmp.path().join(dir)).unwrap();
    }
    std::fs::write(tmp.path().join("www/.keep"), b"").unwrap();

    let keeping = root_entries_to_remove(tmp.path(), true);
    assert!(!keeping.iter().any(|p| p.ends_with("www")), "{keeping:?}");
    assert_eq!(keeping.len(), 6);

    let wiping = root_entries_to_remove(tmp.path(), false);
    assert_eq!(wiping.len(), 7);
    assert!(wiping.iter().any(|p| p.ends_with("www")));
}

#[test]
fn an_uppercase_www_is_kept_too_because_apfs_is_case_insensitive() {
    // `paths.www()` would still open a directory created as `WWW`, so a byte-for-byte filter
    // would delete the projects of a user whose volume folded the case.
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join("WWW")).unwrap();
    std::fs::create_dir_all(tmp.path().join("config")).unwrap();

    let keeping = root_entries_to_remove(tmp.path(), true);
    assert_eq!(keeping.len(), 1, "{keeping:?}");
    assert!(keeping[0].ends_with("config"), "{keeping:?}");
}

#[test]
fn a_root_that_cannot_be_read_yields_nothing_rather_than_guessing() {
    // Deep enough to pass the lexical shape test, so this really does exercise the read_dir
    // failure branch and not the guard above it.
    let gone = {
        let tmp = tempfile::tempdir().unwrap();
        tmp.path().to_path_buf()
    };
    assert!(!gone.exists(), "the temp dir is removed when it drops");
    assert!(gone.is_absolute() && gone.components().count() >= 3);
    assert!(
        root_entries_to_remove(&gone, true).is_empty(),
        "a root that is already gone is nothing to do"
    );
}

#[test]
fn the_root_step_takes_the_site_files_and_the_env_backups_with_it() {
    // Plan 05's backlog asked for a per-site enumeration here. There must not be one: every
    // site-owned file lives inside the root, so removing the root's top-level entries covers
    // them all — including `backups/env/<id>/`, the `.env` copies kept inside the root on
    // purpose. The user's project folder is the one site-owned thing outside, and `www` is
    // what keeps it.
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let owned = [
        "config/sites.json",
        "config/nginx/sites/20-shop.conf",
        "logs/nginx/sites/shop.error.log",
        "backups/env/shop/.env-20260917120000",
        "ssl/sites/shop.test/cert.pem",
    ];
    for file in owned {
        let path = root.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"x").unwrap();
    }
    let project = root.join("www/shop/artisan");
    std::fs::create_dir_all(project.parent().unwrap()).unwrap();
    std::fs::write(&project, b"x").unwrap();

    let removed = root_entries_to_remove(root, true);
    for file in owned {
        let path = root.join(file);
        assert!(
            removed.iter().any(|entry| path.starts_with(entry)),
            "{file} is not covered by {removed:?}"
        );
    }
    assert!(
        !removed.iter().any(|entry| project.starts_with(entry)),
        "the user's project must survive: {removed:?}"
    );
}

/// Item 21: `src/types/uninstall.ts` mirrors these two DTOs field for field, and the frontend
/// branches on `needsAdmin` (the password-dialog warning in the confirm dialog) and on
/// `optional` (which failures are advisory). A `#[serde(rename)]` or a renamed field would
/// break both silently — nothing else in the crate pins the wire names.
#[test]
fn the_uninstall_dtos_serialise_under_the_names_the_frontend_reads() {
    let step = step(
        StepId::RemoveResolvers,
        "Çözümleyici dosyaları".into(),
        "/etc/resolver/test".into(),
        true,
        false,
    );
    let json = serde_json::to_value(&step).unwrap();
    assert_eq!(json["id"], "removeResolvers");
    assert_eq!(json["title"], "Çözümleyici dosyaları");
    assert_eq!(json["detail"], "/etc/resolver/test");
    assert_eq!(json["needsAdmin"], true);
    assert_eq!(json["optional"], false);

    // `UninstallOptions` travels the other way — the webview sends it — so both directions are
    // pinned: `keepWww` in, `keepWww` out.
    let options: UninstallOptions =
        serde_json::from_value(serde_json::json!({ "keepWww": false, "confirmation": "x" }))
            .unwrap();
    assert!(!options.keep_www);
    assert_eq!(options.confirmation, "x");
    let back = serde_json::to_value(&options).unwrap();
    assert_eq!(back["keepWww"], false);
    assert_eq!(back["confirmation"], "x");
    // Defaulted: the dialog's own default is "keep the projects".
    let bare: UninstallOptions = serde_json::from_value(serde_json::json!({})).unwrap();
    assert!(bare.keep_www, "an omitted keepWww must not delete www/");
}
