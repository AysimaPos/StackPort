//! Pure: a snapshot of the app in, a menu description out. No Tauri types in here.
//!
//! Every string comes from [`crate::tray::labels`], which is the one place a native (tray or
//! app-menu) label is spelled — a native menu cannot call the frontend's `t()`, but it still
//! follows the language setting (see the plan's Global Constraints).
use crate::services::runtime::{ServiceState, ServiceStatus};
use crate::tray::labels::{label, service_name, LabelKey, Language};

/// The menu ids and their inverse, split out for the size rule (Plan 07) and re-exported here:
/// `tray::model::ID_QUIT` and `tray::model::parse_action` are still the public spelling.
#[path = "ids.rs"]
mod ids;
pub use ids::{
    parse_action, ID_ALL_START, ID_ALL_STOP, ID_OPEN, ID_PHPMYADMIN, ID_QUIT, PREFIX_SERVICE,
    PREFIX_SITE,
};

/// The state vocabulary (health rollup, label, glyph, verb gates), also split out for the size
/// rule; `TrayHealth`, `health` and `state_label` keep their `tray::model::…` spelling.
#[path = "state.rs"]
mod state;
use state::{can_start, can_stop, state_dot};
pub use state::{health, state_label, TrayHealth};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraySite {
    pub id: String,
    pub label: String,
    /// Kept for the caller's convenience; never baked into a menu id.
    pub url: String,
}

/// A snapshot of the app a menu is built from. `PartialEq`/`Eq` are not derived here:
/// `services::runtime::ServiceStatus` (which this struct carries a `Vec` of) does not implement
/// them — it embeds `Option<AppError>` and is compared with `matches!`/field access everywhere
/// else in the crate, never whole-struct equality — so `Vec<ServiceStatus>` cannot satisfy those
/// bounds either. Nothing here needs to compare two whole snapshots.
#[derive(Debug, Clone, Default)]
pub struct TraySnapshot {
    /// From `AppConfig.language` through `Language::from_code`; every label follows it.
    pub lang: Language,
    pub configured: bool,
    pub setup_completed: bool,
    pub quitting: bool,
    pub services: Vec<ServiceStatus>,
    pub sites: Vec<TraySite>,
    /// `sites.json` could not be read (Plan 05 makes that an error, not an empty list).
    pub sites_error: bool,
    pub phpmyadmin_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayItem {
    /// A disabled line of text.
    Text(String),
    Separator,
    Command {
        id: String,
        label: String,
        enabled: bool,
    },
    /// Always openable. There is deliberately **no** `enabled` flag: macOS refuses to open a
    /// disabled submenu, so an explanation parked inside one could never be read — which is why
    /// `sites_item` answers "no sites" and "unreadable" with a `Text` line instead. A knob here
    /// would only invite that bug back (item 21).
    Submenu {
        label: String,
        items: Vec<TrayItem>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayMenu {
    pub health: TrayHealth,
    pub tooltip: String,
    pub items: Vec<TrayItem>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceVerb {
    Start,
    Stop,
    Restart,
    Reload,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayAction {
    Service { id: String, verb: ServiceVerb },
    StartAll,
    StopAll,
    OpenSite(String),
    OpenPhpMyAdmin,
    ShowWindow,
    Quit,
}

fn command(id: String, label: &str, enabled: bool) -> TrayItem {
    TrayItem::Command {
        id,
        label: label.to_string(),
        enabled,
    }
}

fn service_item(lang: Language, s: &ServiceStatus) -> TrayItem {
    let mut items = vec![
        command(
            format!("{PREFIX_SERVICE}{}:start", s.id),
            label(lang, LabelKey::Start),
            can_start(s),
        ),
        command(
            format!("{PREFIX_SERVICE}{}:stop", s.id),
            label(lang, LabelKey::Stop),
            can_stop(s),
        ),
        command(
            format!("{PREFIX_SERVICE}{}:restart", s.id),
            label(lang, LabelKey::Restart),
            true,
        ),
    ];
    if s.supports_reload {
        items.push(command(
            format!("{PREFIX_SERVICE}{}:reload", s.id),
            label(lang, LabelKey::Reload),
            s.state == ServiceState::Running,
        ));
    }
    TrayItem::Submenu {
        label: format!(
            "{} {} · {}",
            state_dot(s.state),
            service_name(lang, &s.id, &s.name),
            state_label(lang, s.state)
        ),
        items,
    }
}

/// With sites: an enabled submenu. Without them — none yet, or a `sites.json` nobody could
/// read — **one disabled line that says so itself**, never a disabled submenu with the
/// explanation inside it: macOS refuses to open a disabled submenu, so that explanation could
/// never be read (fix round 1). The label is `Siteler — <reason>` in both languages.
fn sites_item(lang: Language, sites: &[TraySite], sites_error: bool) -> TrayItem {
    let title = label(lang, LabelKey::Sites).to_string();
    if sites_error {
        return TrayItem::Text(format!(
            "{title} — {}",
            label(lang, LabelKey::SitesUnreadable)
        ));
    }
    if sites.is_empty() {
        return TrayItem::Text(format!("{title} — {}", label(lang, LabelKey::NoSites)));
    }
    TrayItem::Submenu {
        label: title,
        items: sites
            .iter()
            .map(|site| command(format!("{PREFIX_SITE}{}", site.id), &site.label, true))
            .collect(),
    }
}

/// `"{running}/{total} servis çalışıyor"` — the one count line the tooltip wears and the menu
/// opens with. Both languages read as a fragment; the tooltip prefixes it with `StackPort — `.
fn count_line(lang: Language, services: &[ServiceStatus]) -> String {
    let running = services
        .iter()
        .filter(|s| s.state == ServiceState::Running)
        .count();
    format!(
        "{running}/{} {}",
        services.len(),
        label(lang, LabelKey::TooltipRunning)
    )
}

/// The one sentence that says where the app stands, in every state: it is both the tooltip and
/// the line the menu opens with, so the two can never drift apart. The brand prefix is a
/// constant, not a label — `TooltipNoServices`/`TooltipQuitting` already carry it in the table.
fn status_line(lang: Language, snapshot: &TraySnapshot) -> String {
    if snapshot.quitting {
        label(lang, LabelKey::TooltipQuitting).to_string()
    } else if !snapshot.configured || !snapshot.setup_completed {
        format!("StackPort — {}", label(lang, LabelKey::SetupIncomplete))
    } else if snapshot.services.is_empty() {
        label(lang, LabelKey::TooltipNoServices).to_string()
    } else {
        format!("StackPort — {}", count_line(lang, &snapshot.services))
    }
}

pub fn build(snapshot: &TraySnapshot) -> TrayMenu {
    let lang = snapshot.lang;
    let health = health(&snapshot.services);
    let tooltip = status_line(lang, snapshot);
    let header = TrayItem::Text(tooltip.clone());
    if snapshot.quitting {
        return TrayMenu {
            health,
            tooltip,
            items: vec![header],
        };
    }
    if !snapshot.configured || !snapshot.setup_completed {
        return TrayMenu {
            health: TrayHealth::Stopped,
            tooltip,
            items: vec![
                header,
                TrayItem::Separator,
                command(ID_OPEN.into(), label(lang, LabelKey::OpenWindow), true),
                TrayItem::Separator,
                command(ID_QUIT.into(), label(lang, LabelKey::Quit), true),
            ],
        };
    }

    let mut items = vec![header, TrayItem::Separator];
    if !snapshot.services.is_empty() {
        items.extend(snapshot.services.iter().map(|s| service_item(lang, s)));
        items.push(TrayItem::Separator);
    }
    items.push(command(
        ID_ALL_START.into(),
        label(lang, LabelKey::StartAll),
        snapshot.services.iter().any(can_start),
    ));
    items.push(command(
        ID_ALL_STOP.into(),
        label(lang, LabelKey::StopAll),
        snapshot.services.iter().any(can_stop),
    ));
    items.push(TrayItem::Separator);
    items.push(sites_item(lang, &snapshot.sites, snapshot.sites_error));
    if snapshot.phpmyadmin_url.is_some() {
        items.push(command(
            ID_PHPMYADMIN.into(),
            label(lang, LabelKey::PhpMyAdmin),
            true,
        ));
    }
    items.push(TrayItem::Separator);
    items.push(command(
        ID_OPEN.into(),
        label(lang, LabelKey::OpenWindow),
        true,
    ));
    // The quiet signature under the door-opener: which build of the app is answering this menu.
    items.push(TrayItem::Text(format!(
        "{} {}",
        label(lang, LabelKey::Version),
        env!("CARGO_PKG_VERSION")
    )));
    items.push(TrayItem::Separator);
    items.push(command(ID_QUIT.into(), label(lang, LabelKey::Quit), true));

    TrayMenu {
        health,
        tooltip,
        items,
    }
}

#[cfg(test)]
#[path = "model_ids_tests.rs"]
mod ids_tests;
#[cfg(test)]
#[path = "model_tests.rs"]
mod tests;
