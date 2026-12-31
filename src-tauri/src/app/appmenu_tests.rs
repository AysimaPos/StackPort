use super::*;

#[test]
fn the_menu_follows_the_configured_language() {
    assert_eq!(menu_language(Some("en")), Language::En);
    assert_eq!(menu_language(Some("tr")), Language::Tr);
    // anything unknown is Turkish, the same fallback the frontend's `t()` uses
    assert_eq!(menu_language(Some("de")), Language::Tr);
    // no runtime yet (setup is unfinished), so there is no configured language to read
    assert_eq!(menu_language(None), Language::default());
}

#[test]
fn every_label_the_menu_needs_is_answered_in_both_languages() {
    let source = include_str!("appmenu.rs");
    for item in [
        "about(None)",
        "services()",
        "hide()",
        "hide_others()",
        "show_all()",
        "undo()",
        "redo()",
        "cut()",
        "copy()",
        "paste()",
        "select_all()",
        "minimize()",
        "close_window()",
    ] {
        assert!(
            !source.contains(&format!(".{item}")),
            "{item} is English in tauri"
        );
    }
    assert_eq!(label(Language::Tr, LabelKey::MenuQuit), "StackPort'tan Çık");
    assert_eq!(label(Language::En, LabelKey::MenuQuit), "Quit StackPort");
}

/// Both menus' ids reach both handlers, so each has to be deaf to the other's (audit 9-N2).
#[test]
fn our_quit_id_is_not_the_trays_and_the_tray_cannot_parse_it() {
    assert_ne!(MENU_QUIT, crate::tray::model::ID_QUIT);
    assert!(crate::tray::model::parse_action(MENU_QUIT).is_none());
}
