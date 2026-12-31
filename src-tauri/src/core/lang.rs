//! The language everything the user reads is written in: `AppConfig.language`, kept here so a
//! message can be worded without a handle to the config.
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

/// `Default` is Turkish so `TraySnapshot::default()` (used by tests and by the "no runtime yet"
/// path) does not have to name a language.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Language {
    #[default]
    Tr,
    En,
}

impl Language {
    /// `AppConfig.language` is a `String`; anything that is not `"en"` is Turkish, which is the
    /// same fallback the frontend's `t()` uses.
    pub fn from_code(code: &str) -> Self {
        match code {
            "en" => Language::En,
            _ => Language::Tr,
        }
    }

    /// What `AppConfig.language` holds.
    pub fn code(self) -> &'static str {
        match self {
            Language::Tr => "tr",
            Language::En => "en",
        }
    }

    /// The first of the user's languages that StackPort speaks, and English when it speaks none
    /// of them. The codes are the ones macOS keeps, such as `tr-TR`.
    pub fn preferred(codes: impl IntoIterator<Item = String>) -> Self {
        codes
            .into_iter()
            .find_map(|code| match code.split(['-', '_']).next() {
                Some("tr") => Some(Language::Tr),
                Some("en") => Some(Language::En),
                _ => None,
            })
            .unwrap_or(Language::En)
    }
}

static SYSTEM: OnceLock<Language> = OnceLock::new();

/// The language of a configuration nobody has chosen one for yet: the Mac's, as
/// [`crate::app::locale::install`] found it when the app started. Turkish where nothing asked
/// macOS, which is every test.
pub fn system() -> Language {
    SYSTEM.get().copied().unwrap_or_default()
}

/// Once, before the first configuration is read; a later answer is ignored.
pub fn set_system(language: Language) {
    let _ = SYSTEM.set(language);
}

static ENGLISH: AtomicBool = AtomicBool::new(false);

thread_local! {
    static WORDING: Cell<Option<Language>> = const { Cell::new(None) };
}

/// The language to word a text in right now.
pub fn current() -> Language {
    WORDING.get().unwrap_or_else(|| {
        if ENGLISH.load(Ordering::Relaxed) {
            Language::En
        } else {
            Language::Tr
        }
    })
}

/// Called by the config store alone, whenever the config is read or changed.
///
/// Unit tests share one process and most of them read Turkish sentences, so there the choice
/// stays on the thread that made it.
pub fn set(language: Language) {
    if cfg!(test) {
        WORDING.set(Some(language));
    } else {
        ENGLISH.store(language == Language::En, Ordering::Relaxed);
    }
}

/// Runs `f` as if `language` were the chosen one, on this thread only.
pub fn with<R>(language: Language, f: impl FnOnce() -> R) -> R {
    struct Restore(Option<Language>);
    impl Drop for Restore {
        fn drop(&mut self) {
            WORDING.set(self.0);
        }
    }
    let _restore = Restore(WORDING.replace(Some(language)));
    f()
}

#[cfg(test)]
#[path = "lang_tests.rs"]
mod tests;
