//! The menu ids the tray hands to macOS, and the one function that reads them back.
//!
//! Split out of `tray/model.rs` (Plan 07) for the size rule: a menu id is a string that crosses
//! into muda and comes back in a click event, so building it and parsing it belong together and
//! apart from the model. `tray::model` re-exports every name, so no caller changed.
use super::{ServiceVerb, TrayAction};

pub const ID_ALL_START: &str = "all:start";
pub const ID_ALL_STOP: &str = "all:stop";
pub const ID_PHPMYADMIN: &str = "pma";
pub const ID_OPEN: &str = "open";
pub const ID_QUIT: &str = "quit";
pub const PREFIX_SERVICE: &str = "svc:";
pub const PREFIX_SITE: &str = "site:";

/// The inverse of the ids [`build`] hands out. Anything else is `None` — a menu event for an id
/// this build does not know about is ignored, never guessed at.
pub fn parse_action(id: &str) -> Option<TrayAction> {
    match id {
        ID_ALL_START => return Some(TrayAction::StartAll),
        ID_ALL_STOP => return Some(TrayAction::StopAll),
        ID_PHPMYADMIN => return Some(TrayAction::OpenPhpMyAdmin),
        ID_OPEN => return Some(TrayAction::ShowWindow),
        ID_QUIT => return Some(TrayAction::Quit),
        _ => {}
    }
    if let Some(rest) = id.strip_prefix(PREFIX_SERVICE) {
        let (service, verb) = rest.rsplit_once(':')?;
        if service.is_empty() {
            return None;
        }
        let verb = match verb {
            "start" => ServiceVerb::Start,
            "stop" => ServiceVerb::Stop,
            "restart" => ServiceVerb::Restart,
            "reload" => ServiceVerb::Reload,
            _ => return None,
        };
        return Some(TrayAction::Service {
            id: service.to_string(),
            verb,
        });
    }
    if let Some(site) = id.strip_prefix(PREFIX_SITE) {
        if site.is_empty() {
            return None;
        }
        return Some(TrayAction::OpenSite(site.to_string()));
    }
    None
}
