pub mod app;
pub mod autostart;
pub mod commands;
pub mod core;
pub mod dns;
pub mod doctor;
pub mod installer;
pub mod mysql;
pub mod nginx;
pub mod php;
pub mod privileged;
pub mod process;
pub mod services;
pub mod settings;
pub mod shell;
pub mod sites;
pub mod ssl;
pub mod templates;
pub mod tray;
pub mod uninstall;

use std::sync::Arc;

use tauri::Manager;
use tauri_plugin_log::{Builder as LogBuilder, RotationStrategy, Target, TargetKind};

use crate::core::events::{EventSink, TauriSink};
use crate::core::state::{bootstrap_runtime, AppState};
use crate::installer::manifest::Manifest;
use crate::services::registry::Registry;

pub fn run() {
    crate::app::locale::install();
    let log_level = if cfg!(debug_assertions) {
        log::LevelFilter::Debug
    } else {
        log::LevelFilter::Info
    };
    let builder = tauri::Builder::default()
        // `Builder::build()` installs `Menu::default` unless this is off, and that menu's Quit
        // is `PredefinedMenuItem::quit` -> `terminate:`, which nothing can intercept (tao
        // implements no `applicationShouldTerminate:`). Ours is a custom item that delivers a
        // `MenuEvent` instead; `app::appmenu::install` builds it in `setup()`.
        .enable_macos_default_menu(false)
        .on_menu_event(|app, event| {
            // The tray's ids arrive here too, and the tray's own handler sees this one: both
            // are id-matched, so neither can act on the other's items.
            if event.id().as_ref() == crate::app::appmenu::MENU_QUIT {
                crate::app::quit::request_quit(app);
            }
        })
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            // A second launch brings the window forward, with the Dock icon back (spec §6).
            crate::app::window::show(app);
        }))
        .plugin(
            LogBuilder::new()
                .level(log_level)
                .level_for("hyper", log::LevelFilter::Warn)
                .level_for("reqwest", log::LevelFilter::Warn)
                .targets([
                    Target::new(TargetKind::Stdout),
                    Target::new(TargetKind::LogDir {
                        file_name: Some("stackport".into()),
                    }),
                    Target::new(TargetKind::Webview),
                ])
                .max_file_size(5_000_000)
                // 5 files x 5 MB is the cap. The rotated `stackport_<date>.log` files are log
                // sources of their own (`services::logsources`), so they stay reachable from the
                // Logs page instead of growing without bound behind it.
                .rotation_strategy(RotationStrategy::KeepSome(5))
                .build(),
        )
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_notification::init())
        // SIZE | POSITION only — never `StateFlags::default()`, which is every flag.
        // `restore_state` ends with `if flags.contains(VISIBLE) && should_show { show() }`, and
        // on a first run (no state file) `should_show` is true: the default flags would show
        // the window past `tauri.conf.json`'s `"visible": false` and break the hidden login
        // start. MAXIMIZED/FULLSCREEN are left out because `app::window::show` applies the
        // configured `windowMode` itself — which is also why the restored geometry is only
        // visible in `normal` mode, and that is not a bug to fix.
        .plugin(
            tauri_plugin_window_state::Builder::default()
                .with_state_flags(
                    tauri_plugin_window_state::StateFlags::SIZE
                        | tauri_plugin_window_state::StateFlags::POSITION,
                )
                .build(),
        )
        .setup(|app| {
            let sink: Arc<dyn EventSink> = Arc::new(TauriSink {
                app: app.handle().clone(),
            });
            let manifest = Arc::new(Manifest::bundled()?);
            let registry = Arc::new(Registry::default_registry());
            let http = crate::installer::download::http_client()?;
            let state = AppState::new(sink, manifest, registry, http);
            match bootstrap_runtime(&crate::core::config::pointer_file()) {
                Ok(Some(rt)) => state.set_runtime(rt),
                Ok(None) => log::info!("StackPort root not configured yet"),
                Err(e) => log::error!("bootstrap failed: {e}"),
            }
            // Read before the state is handed over, so nothing here needs the panicking
            // `Manager::state::<T>()` (CLAUDE.md §4.3).
            let (configured, completed, start_hidden) = match state.runtime() {
                Ok(rt) => {
                    let config = rt.config.get();
                    (true, config.setup.completed, config.start_hidden)
                }
                Err(_) => (false, false, true),
            };
            app.manage(state);
            app.manage(crate::app::quit::QuitFlag::default());
            // An app with no menu still works, so a failure here is logged and nothing else.
            if let Err(e) = crate::app::appmenu::install(app.handle()) {
                log::error!("app menu not installed: {e}");
            }
            crate::app::window::install(app.handle());
            crate::app::notify::install(app.handle());
            crate::app::updates::install(app.handle());
            // A tray that could not be created must not stop the app from starting: the window
            // still works and every action the menu offers has a button behind it as well.
            if let Err(e) = crate::tray::install(app.handle()) {
                log::error!("tray could not be installed: {e}");
            }
            // Boot last, once every listener is in place (fix round 1, M1): a service that fails
            // in the first instants of a hidden login start emits its `service:status` before
            // anything else can report it, and the notification is then the only channel there
            // is. `try_state` because the state has been handed over by now.
            match app.try_state::<AppState>() {
                Some(state) => commands::services::spawn_boot_if_configured(&state),
                // Unreachable: `manage` ran a few lines up. Say so rather than boot silently.
                None => {
                    log::error!("the application state went missing right after it was managed")
                }
            }
            let args: Vec<String> = std::env::args().collect();
            if crate::app::window::should_start_hidden(&args, configured, completed, start_hidden) {
                // A bundled build is already an accessory app (`Info.plist` sets
                // `LSUIElement`); this is what keeps an unbundled dev build from putting a Dock
                // icon up for a window nobody is going to see.
                if let Err(e) = app
                    .handle()
                    .set_activation_policy(tauri::ActivationPolicy::Accessory)
                {
                    log::warn!("could not start as an accessory app: {e}");
                }
                log::info!("started hidden in the menu bar");
            } else {
                crate::app::window::show_when_loaded(app.handle());
            }
            Ok(())
        })
        .on_page_load(crate::app::window::on_page_load)
        .invoke_handler(tauri::generate_handler![
            commands::setup::setup_get_state,
            commands::setup::setup_choose_root,
            commands::setup::setup_create_root,
            commands::setup::setup_complete,
            commands::setup::setup_skip_step,
            commands::settings::settings_get,
            commands::settings::settings_update,
            commands::settings::settings_view,
            commands::settings::settings_preview,
            commands::settings::settings_set_login_item,
            commands::settings::settings_set_path_integration,
            commands::settings::settings_rerun_setup,
            commands::settings::settings_uninstall_plan,
            commands::settings::settings_uninstall,
            commands::packages::packages_catalog,
            commands::packages::packages_catalog_info,
            commands::packages::packages_refresh_catalog,
            commands::packages::packages_install,
            commands::packages::packages_update,
            commands::packages::packages_uninstall,
            commands::packages::packages_remove_replaced,
            commands::packages::packages_dismiss_series,
            commands::jobs::jobs_list,
            commands::jobs::jobs_get,
            commands::jobs::jobs_cancel,
            commands::system::system_info,
            commands::system::system_open_url,
            commands::system::system_reveal,
            commands::system::system_open_terminal,
            commands::services::services_list,
            commands::services::services_start,
            commands::services::services_stop,
            commands::services::services_restart,
            commands::services::services_reload,
            commands::services::services_start_all,
            commands::services::services_stop_all,
            commands::services::services_set_autostart,
            commands::nginx::nginx_test_config,
            commands::php::php_get_config,
            commands::php::php_save_settings,
            commands::php::php_save_ini,
            commands::php::php_save_pool,
            commands::php::php_reset_ini,
            commands::nginx::nginx_get_config,
            commands::nginx::nginx_save_settings,
            commands::nginx::nginx_save_custom_http,
            commands::mysql::mysql_get_view,
            commands::mysql::mysql_save_settings,
            commands::mysql::mysql_save_cnf,
            commands::mysql::mysql_change_root_password,
            commands::mysql::mysql_reset_root_password,
            commands::mysql::mysql_databases,
            commands::mysql::mysql_create_database,
            commands::mysql::mysql_drop_database,
            commands::dns::dns_status,
            commands::dns::dns_install_resolvers,
            commands::dns::dns_add_tld,
            commands::dns::dns_remove_tld,
            commands::dns::dns_test,
            commands::ssl::ssl_status,
            commands::ssl::ssl_trust_ca,
            commands::ssl::ssl_untrust_ca,
            commands::ssl::ssl_apply_firefox_policy,
            commands::ssl::ssl_remove_firefox_policy,
            commands::ssl::ssl_regenerate_ca,
            commands::ssl_sites::ssl_renew_site,
            commands::logs::logs_sources,
            commands::logs::logs_read,
            commands::logs::logs_clear,
            commands::doctor::doctor_run,
            commands::doctor::doctor_fix,
            commands::sites::sites_list,
            commands::sites::sites_pick_folder,
            commands::sites::sites_detect,
            commands::sites::sites_add,
            commands::sites::sites_update,
            commands::sites::sites_remove,
            commands::sites_doctor::sites_doctor,
            commands::sites_doctor::sites_doctor_fix,
            commands::sites_env::sites_env_preview,
            commands::sites_env::sites_env_apply,
            commands::app::app_show_window,
            commands::app::app_quit,
        ]);

    // The login item only means anything for the installed bundle: `tauri dev` runs an
    // unbundled binary from `target/debug`, and a LaunchAgent pointing there would start
    // something that is not the app the user installed (CLAUDE.md §8). `autostart::{state,set}`
    // are gated the same way, and both go through `try_state` because `autolaunch()` panics
    // when the plugin is not registered.
    #[cfg(not(debug_assertions))]
    let builder = builder.plugin(tauri_plugin_autostart::init(
        tauri_plugin_autostart::MacosLauncher::LaunchAgent,
        Some(vec![crate::autostart::HIDDEN_FLAG]),
    ));

    builder
        .build(tauri::generate_context!())
        .unwrap_or_else(|e| {
            // Nothing is running yet and there is no window to report this in, so the only
            // thing left is to say why in the log and leave a non-zero exit code behind.
            log::error!("could not build the Tauri application: {e}");
            eprintln!("StackPort could not start: {e}");
            std::process::exit(1);
        })
        .run(crate::app::lifecycle::on_run_event);
}
