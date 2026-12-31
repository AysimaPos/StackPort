//! The one two-language table for every native (tray + app menu) label.
//!
//! A macOS menu is built in Rust, so it cannot go through the frontend's `t()` — but it still
//! has to follow the language setting (controller ruling, 2026-09-17). One table, two columns,
//! and a test that proves neither column has a hole.

pub use crate::core::lang::Language;
use crate::dns::service::{DNS_ID, DNS_NAME};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LabelKey {
    // service verbs
    Start,
    Stop,
    Restart,
    Reload,
    StartAll,
    StopAll,
    // sections
    Sites,
    NoSites,
    SitesUnreadable,
    PhpMyAdmin,
    OpenWindow,
    Quit,
    SetupIncomplete,
    /// The one service whose name is a description rather than a product.
    BuiltInDns,
    // service states
    StateStopped,
    StateStarting,
    StateRunning,
    StateStopping,
    StateFailed,
    // tooltips
    TooltipNoServices,
    TooltipRunning, // "{running}/{total}"
    TooltipQuitting,
    /// The menu's quiet signature line: `"{word} {CARGO_PKG_VERSION}"`.
    Version,
    // app menu
    MenuEdit,
    MenuWindow,
    MenuQuit,
    MenuAbout,
    MenuServices,
    MenuHide,
    MenuHideOthers,
    MenuShowAll,
    MenuUndo,
    MenuRedo,
    MenuCut,
    MenuCopy,
    MenuPaste,
    MenuSelectAll,
    MenuMinimize,
    MenuClose,
    // notifications
    NoticeFailedTitle,
    NoticeStartFailedTitle,
    NoticeFailedBody,
    NoticeSeriesTitle,
    NoticeSeriesBody,
}

/// Which of the two failure titles a `Failed` deserves.
///
/// `Failed` is where a crash and a failed *start* both land, and one word cannot honestly cover
/// both: "çalışmıyor" reads as "it stopped" about a service that never came up at all. The
/// notifier answers this from what it has seen (`app::notify::SeenRunning`), because the
/// `service:status` payload carries no previous state — and `ServiceStatus` is a DTO the frontend
/// mirrors field for field, so it does not grow one for a native notification's sake.
pub fn failed_title_key(ever_running: bool) -> LabelKey {
    match ever_running {
        true => LabelKey::NoticeFailedTitle,
        false => LabelKey::NoticeStartFailedTitle,
    }
}

/// Every key, so a test can walk the table. Keep in sync with the enum — the test is what
/// catches a key that was added here and forgotten in `label`.
pub const LABEL_KEYS: &[LabelKey] = &[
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

/// `(Turkish, English)` for one key. A `match` rather than a map so the compiler refuses a
/// half-added variant.
pub fn label(lang: Language, key: LabelKey) -> &'static str {
    let (tr, en) = match key {
        LabelKey::Start => ("Başlat", "Start"),
        LabelKey::Stop => ("Durdur", "Stop"),
        LabelKey::Restart => ("Yeniden başlat", "Restart"),
        LabelKey::Reload => ("Yeniden yükle", "Reload"),
        LabelKey::StartAll => ("Tümünü başlat", "Start all"),
        LabelKey::StopAll => ("Tümünü durdur", "Stop all"),
        LabelKey::Sites => ("Siteler", "Sites"),
        // Both are **fragments**, appended to `Sites` as "Siteler — site yok" (fix round 1):
        // the empty and the unreadable cases are a single disabled line rather than a submenu,
        // because macOS will not open a disabled submenu and an explanation inside one can
        // never be read.
        LabelKey::NoSites => ("site yok", "no sites"),
        LabelKey::SitesUnreadable => ("liste okunamadı", "the list is unreadable"),
        LabelKey::PhpMyAdmin => ("phpMyAdmin'i aç", "Open phpMyAdmin"),
        LabelKey::OpenWindow => ("StackPort'u aç", "Open StackPort"),
        LabelKey::Quit => ("Çık", "Quit"),
        LabelKey::SetupIncomplete => ("Kurulum tamamlanmadı", "Setup is not finished"),
        LabelKey::BuiltInDns => (DNS_NAME, "Built-in DNS"),
        // Same five words as the Services page (`src/i18n/tr.ts`, `services.state.*`).
        LabelKey::StateStopped => ("durdu", "stopped"),
        LabelKey::StateStarting => ("başlıyor", "starting"),
        LabelKey::StateRunning => ("çalışıyor", "running"),
        LabelKey::StateStopping => ("durduruluyor", "stopping"),
        LabelKey::StateFailed => ("hata", "failed"),
        LabelKey::TooltipNoServices => (
            "StackPort — kurulu servis yok",
            "StackPort — no services installed",
        ),
        LabelKey::TooltipRunning => ("servis çalışıyor", "services running"),
        LabelKey::TooltipQuitting => ("StackPort — Durduruluyor…", "StackPort — Stopping…"),
        LabelKey::Version => ("Sürüm", "Version"),
        LabelKey::MenuEdit => ("Düzenle", "Edit"),
        LabelKey::MenuWindow => ("Pencere", "Window"),
        LabelKey::MenuQuit => ("StackPort'tan Çık", "Quit StackPort"),
        LabelKey::MenuAbout => ("StackPort Hakkında", "About StackPort"),
        LabelKey::MenuServices => ("Servisler", "Services"),
        LabelKey::MenuHide => ("StackPort'u Gizle", "Hide StackPort"),
        LabelKey::MenuHideOthers => ("Diğerlerini Gizle", "Hide Others"),
        LabelKey::MenuShowAll => ("Tümünü Göster", "Show All"),
        LabelKey::MenuUndo => ("Geri Al", "Undo"),
        LabelKey::MenuRedo => ("Yinele", "Redo"),
        LabelKey::MenuCut => ("Kes", "Cut"),
        LabelKey::MenuCopy => ("Kopyala", "Copy"),
        LabelKey::MenuPaste => ("Yapıştır", "Paste"),
        LabelKey::MenuSelectAll => ("Tümünü Seç", "Select All"),
        LabelKey::MenuMinimize => ("Küçült", "Minimize"),
        LabelKey::MenuClose => ("Pencereyi Kapat", "Close Window"),
        // Both titles are used as a suffix after the service name ("Nginx çalışmıyor" / "Nginx
        // is not running"), the body only when the failure carried no message of its own. Which
        // of the two a failure gets is [`failed_title_key`]'s decision: a service that had been
        // running and died is not running any more, and one that never came up could not start.
        // Neither sentence is true of the other case, which is why there are two.
        LabelKey::NoticeFailedTitle => ("çalışmıyor", "is not running"),
        LabelKey::NoticeStartFailedTitle => ("başlatılamadı", "could not start"),
        LabelKey::NoticeFailedBody => (
            "Ayrıntı için Servisler sayfasına bak",
            "See the Services page for details",
        ),
        LabelKey::NoticeSeriesTitle => ("Yeni sürüm", "New version"),
        LabelKey::NoticeSeriesBody => (
            "Kurmak istersen Servisler sayfasında",
            "Install it from the Services page if you like",
        ),
    };
    match lang {
        Language::Tr => tr,
        Language::En => en,
    }
}

/// What the menu and the notifications call a service. The status carries one name, Turkish for
/// the built-in DNS server; the frontend does the same in `src/lib/names.ts`.
pub fn service_name<'a>(lang: Language, id: &str, name: &'a str) -> &'a str {
    match id {
        DNS_ID => label(lang, LabelKey::BuiltInDns),
        _ => name,
    }
}

#[cfg(test)]
#[path = "labels_tests.rs"]
mod tests;
