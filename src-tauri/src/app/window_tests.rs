use super::*;

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

#[test]
fn the_hidden_flag_is_recognised_wherever_it_sits() {
    assert!(has_hidden_flag(&args(&[
        "/Applications/StackPort.app/Contents/MacOS/StackPort",
        "--hidden"
    ])));
    assert!(has_hidden_flag(&args(&[
        "stackport",
        "--hidden",
        "--other"
    ])));
    assert!(!has_hidden_flag(&args(&["stackport"])));
    assert!(!has_hidden_flag(&args(&["stackport", "-hidden"])));
    assert!(!has_hidden_flag(&[]));
}

#[test]
fn a_login_start_stays_hidden_only_when_everything_agrees() {
    let hidden = args(&["stackport", "--hidden"]);
    assert!(should_start_hidden(&hidden, true, true, true));
    // spec §6: an unfinished setup or a missing root must still show the wizard
    assert!(!should_start_hidden(&hidden, false, true, true));
    assert!(!should_start_hidden(&hidden, true, false, true));
    // the user turned the preference off, even though the login item still passes the flag
    assert!(!should_start_hidden(&hidden, true, true, false));
    // a normal launch is never hidden
    assert!(!should_start_hidden(
        &args(&["stackport"]),
        true,
        true,
        true
    ));
}

/// Review I4: the listener ran `is_visible()` **and** `appmenu::install` unguarded, and tauri
/// routes every one of those through `run_main_thread!` — post to the event loop, then
/// `rx.recv()` with no timeout. Event listeners run inline on the emitting thread, and
/// `app::lifecycle::on_exit` `block_on`s the stop sequence on the main thread, so a
/// `settings:changed` emitted from a tokio worker during a logout shutdown parked that worker
/// until the process died. The flag is therefore read first and the probe is lazy behind it —
/// exactly the shape `app::notify::should_notify` uses.
#[test]
fn a_quitting_app_never_probes_the_window_or_rebuilds_the_menu() {
    assert_eq!(
        settings_change_plan(true, true, || panic!(
            "the window must not be probed while quitting"
        )),
        None,
        "None means: do nothing at all, not even the menu"
    );
}

#[test]
fn a_new_window_mode_is_applied_only_while_the_window_is_on_screen() {
    assert_eq!(settings_change_plan(false, true, || true), Some(true));
    assert_eq!(
        settings_change_plan(false, true, || false),
        Some(false),
        "the menu is still rebuilt; only the window mode is skipped"
    );
}

/// Installing a package or switching a service's autostart emits `settings:changed` too. A
/// window the user made smaller must stay as it is.
#[test]
fn any_other_settings_change_leaves_the_window_alone() {
    assert_eq!(
        settings_change_plan(false, false, || panic!("nothing about the window changed")),
        Some(false)
    );
    let applied = AppliedMode::default();
    assert!(
        applied.replace(WindowMode::Maximized),
        "the first one counts"
    );
    assert!(!applied.replace(WindowMode::Maximized));
    assert!(applied.replace(WindowMode::Normal));
    assert!(!applied.replace(WindowMode::Normal));
}

/// AppKit's `zoom:` is a toggle. With `"maximized": true` in the configuration the window was
/// zoomed once at creation and once more by `show()` before the first had run: it grew to the
/// whole screen and shrank back to its smallest size, on every start.
#[test]
fn only_our_own_code_maximises_the_window() {
    let conf: serde_json::Value =
        serde_json::from_str(include_str!("../../tauri.conf.json")).unwrap();
    let window = &conf["app"]["windows"][0];
    assert_eq!(window["label"], MAIN_WINDOW);
    assert_eq!(window["visible"], false);
    for key in ["maximized", "fullscreen"] {
        assert!(
            window[key].is_null(),
            "`{key}` belongs to apply_window_mode"
        );
    }
    // What the window falls back to when the user leaves the maximised state.
    let side = |key: &str| window[key].as_f64().unwrap_or_default();
    assert!(side("width") > side("minWidth"));
    assert!(side("height") > side("minHeight"));
}

/// Without this the page is dark while the window behind it, its drop-down menus and its file
/// dialogs stay light, and a dark start flashes white.
#[test]
fn the_chosen_theme_reaches_the_native_window() {
    assert_eq!(native_theme(Theme::System), None, "None follows macOS");
    assert_eq!(native_theme(Theme::Light), Some(tauri::Theme::Light));
    assert_eq!(native_theme(Theme::Dark), Some(tauri::Theme::Dark));
}

#[test]
fn the_first_appearance_happens_once() {
    let pending = FirstShow::default();
    assert!(!pending.take(), "a hidden login start waits for nobody");
    pending.expect();
    assert!(pending.take());
    assert!(
        !pending.take(),
        "the page and the timeout must not both show it"
    );
}
