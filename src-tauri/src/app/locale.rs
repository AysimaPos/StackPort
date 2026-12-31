//! The language of what macOS itself puts into the app: its own menu items, the file dialogs,
//! the menu of a text field.
//!
//! macOS picks it when the process first asks for a localized string, from the languages in
//! `Info.plist` (`CFBundleLocalizations`) and the user's own order. The chosen language goes in
//! front of that order, for this process only: nothing is written to the preferences. It cannot
//! change while the app runs, so after a switch in the settings these follow at the next start.
use std::path::Path;

use objc2_foundation::{
    ns_string, NSArgumentDomain, NSArray, NSMutableCopying, NSString, NSUserDefaults,
};

use crate::core::config::{load_pointer_from, AppConfig};
use crate::core::lang::{self, Language};
use crate::core::paths::Paths;

/// Only reads: [`crate::core::state::bootstrap_runtime`] comes later, and it is the one that may
/// create or repair the configuration.
fn configured_language(pointer: &Path) -> Language {
    let stored = || {
        let root = load_pointer_from(pointer).ok()??.root_path;
        let text = std::fs::read_to_string(Paths::new(root).config_file()).ok()?;
        let config: serde_json::Value = serde_json::from_str(&text).ok()?;
        Some(config.get("language")?.as_str()?.to_string())
    };
    Language::from_code(&stored().unwrap_or_else(|| AppConfig::default().language))
}

fn announce(language: Language) {
    let code = NSString::from_str(language.code());
    let defaults = NSUserDefaults::standardUserDefaults();
    // What the process was started with stays: this domain is where `-Key value` arguments live.
    // SAFETY: `NSArgumentDomain` is a constant string of Foundation.
    let domain = unsafe { NSArgumentDomain };
    let arguments = defaults.volatileDomainForName(domain).mutableCopy();
    let languages = NSArray::<NSString>::from_slice(&[&*code]);
    arguments.insert(ns_string!("AppleLanguages"), &languages);
    // SAFETY: every value in the domain is a property list object, as the method asks.
    unsafe { defaults.setVolatileDomain_forName(&arguments, domain) };
}

/// The user's own order from System Settings, or what `-AppleLanguages` said at the start.
fn mac_languages() -> Vec<String> {
    NSUserDefaults::standardUserDefaults()
        .stringArrayForKey(ns_string!("AppleLanguages"))
        .map(|list| list.iter().map(|code| code.to_string()).collect())
        .unwrap_or_default()
}

/// Has to run before anything touches AppKit, and before the first configuration is made: a new
/// one starts in the language of the Mac. That has to be asked first, because [`announce`]
/// replaces the answer.
pub fn install() {
    lang::set_system(Language::preferred(mac_languages()));
    announce(configured_language(&crate::core::config::pointer_file()));
}

#[cfg(test)]
#[path = "locale_tests.rs"]
mod tests;
