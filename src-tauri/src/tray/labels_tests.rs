use super::*;

#[test]
fn both_languages_answer_every_key_with_something() {
    for key in LABEL_KEYS {
        for lang in [Language::Tr, Language::En] {
            let text = label(lang, *key);
            assert!(!text.trim().is_empty(), "{lang:?} / {key:?} is empty");
        }
    }
}

#[test]
fn the_two_languages_really_differ_where_they_should() {
    // A table that silently fell back to one language would pass the emptiness test.
    let differing = LABEL_KEYS
        .iter()
        .filter(|k| label(Language::Tr, **k) != label(Language::En, **k))
        .count();
    assert!(
        differing >= LABEL_KEYS.len() / 2,
        "only {differing}/{} keys are translated",
        LABEL_KEYS.len()
    );
}

#[test]
fn an_unknown_language_code_falls_back_to_turkish() {
    assert_eq!(Language::from_code("tr"), Language::Tr);
    assert_eq!(Language::from_code("en"), Language::En);
    assert_eq!(Language::from_code("de"), Language::Tr);
    assert_eq!(Language::from_code(""), Language::Tr);
}

/// `Failed` is where a crash and a failed *start* both land, and one word cannot honestly cover
/// both: "çalışmıyor" reads as "it stopped" for a service that never came up at all. The notifier
/// picks by whether it has ever seen this service running (`app::notify::SeenRunning`).
#[test]
fn a_start_failure_and_a_crash_do_not_share_a_title() {
    assert_eq!(
        label(Language::Tr, LabelKey::NoticeFailedTitle),
        "çalışmıyor"
    );
    assert_eq!(
        label(Language::Tr, LabelKey::NoticeStartFailedTitle),
        "başlatılamadı"
    );
    assert_eq!(
        label(Language::En, LabelKey::NoticeStartFailedTitle),
        "could not start"
    );
    assert_eq!(failed_title_key(true), LabelKey::NoticeFailedTitle);
    assert_eq!(failed_title_key(false), LabelKey::NoticeStartFailedTitle);
}

/// Item 20: `LABEL_KEYS` is hand-written next to the enum, and every other test in this file
/// walks **the slice** — so a variant that was added, given its `label()` arm and then forgotten
/// here would simply never be asked about. This makes that a **compile** error instead: the
/// `match` below has no `_` arm, so `error[E0004]: non-exhaustive patterns` lands the author
/// right here, in the one test whose job it is to keep the two in step.
#[test]
fn every_label_key_variant_is_listed_in_label_keys() {
    const EVERY: &[LabelKey] = &[
        LabelKey::Start,
        LabelKey::Stop,
        LabelKey::Restart,
        LabelKey::Reload,
        LabelKey::StartAll,
        LabelKey::StopAll,
        LabelKey::Sites,
        LabelKey::NoSites,
        LabelKey::SitesUnreadable,
        LabelKey::PhpMyAdmin,
        LabelKey::OpenWindow,
        LabelKey::Quit,
        LabelKey::SetupIncomplete,
        LabelKey::BuiltInDns,
        LabelKey::StateStopped,
        LabelKey::StateStarting,
        LabelKey::StateRunning,
        LabelKey::StateStopping,
        LabelKey::StateFailed,
        LabelKey::TooltipNoServices,
        LabelKey::TooltipRunning,
        LabelKey::TooltipQuitting,
        LabelKey::Version,
        LabelKey::MenuEdit,
        LabelKey::MenuWindow,
        LabelKey::MenuQuit,
        LabelKey::MenuAbout,
        LabelKey::MenuServices,
        LabelKey::MenuHide,
        LabelKey::MenuHideOthers,
        LabelKey::MenuShowAll,
        LabelKey::MenuUndo,
        LabelKey::MenuRedo,
        LabelKey::MenuCut,
        LabelKey::MenuCopy,
        LabelKey::MenuPaste,
        LabelKey::MenuSelectAll,
        LabelKey::MenuMinimize,
        LabelKey::MenuClose,
        LabelKey::NoticeFailedTitle,
        LabelKey::NoticeStartFailedTitle,
        LabelKey::NoticeFailedBody,
        LabelKey::NoticeSeriesTitle,
        LabelKey::NoticeSeriesBody,
    ];
    for key in EVERY {
        // The exhaustiveness gate. Nothing in the body matters; the arms are the point.
        match key {
            LabelKey::Start => {}
            LabelKey::Stop => {}
            LabelKey::Restart => {}
            LabelKey::Reload => {}
            LabelKey::StartAll => {}
            LabelKey::StopAll => {}
            LabelKey::Sites => {}
            LabelKey::NoSites => {}
            LabelKey::SitesUnreadable => {}
            LabelKey::PhpMyAdmin => {}
            LabelKey::OpenWindow => {}
            LabelKey::Quit => {}
            LabelKey::SetupIncomplete => {}
            LabelKey::BuiltInDns => {}
            LabelKey::StateStopped => {}
            LabelKey::StateStarting => {}
            LabelKey::StateRunning => {}
            LabelKey::StateStopping => {}
            LabelKey::StateFailed => {}
            LabelKey::TooltipNoServices => {}
            LabelKey::TooltipRunning => {}
            LabelKey::TooltipQuitting => {}
            LabelKey::Version => {}
            LabelKey::MenuEdit => {}
            LabelKey::MenuWindow => {}
            LabelKey::MenuQuit => {}
            LabelKey::MenuAbout => {}
            LabelKey::MenuServices => {}
            LabelKey::MenuHide => {}
            LabelKey::MenuHideOthers => {}
            LabelKey::MenuShowAll => {}
            LabelKey::MenuUndo => {}
            LabelKey::MenuRedo => {}
            LabelKey::MenuCut => {}
            LabelKey::MenuCopy => {}
            LabelKey::MenuPaste => {}
            LabelKey::MenuSelectAll => {}
            LabelKey::MenuMinimize => {}
            LabelKey::MenuClose => {}
            LabelKey::NoticeFailedTitle => {}
            LabelKey::NoticeStartFailedTitle => {}
            LabelKey::NoticeFailedBody => {}
            LabelKey::NoticeSeriesTitle => {}
            LabelKey::NoticeSeriesBody => {}
        }
        assert!(
            LABEL_KEYS.contains(key),
            "{key:?} is a LabelKey variant but is missing from LABEL_KEYS"
        );
    }
    assert_eq!(
        LABEL_KEYS.len(),
        EVERY.len(),
        "LABEL_KEYS has a duplicate or an entry that is no longer a variant"
    );
}
