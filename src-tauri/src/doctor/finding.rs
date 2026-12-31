//! The wire shape the doctor's two halves share: what a finding is, and where it leads.
use crate::core::text::Text;
use serde::{Deserialize, Serialize};

// One severity scale for the whole app: the site doctor defined it first (Plan 05) and the
// frontend has a single `Severity` type because of that.
pub use crate::sites::doctor::Severity;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CheckId {
    PortConflict,
    PortNotListening,
    ResolverMissing,
    ResolverStale,
    ResolverForeign,
    DnsNotRunning,
    DnsNotAnswering,
    CaMissing,
    CaUntrusted,
    CaExpiring,
    FirefoxPolicy,
    PathMissing,
    PathStale,
    PathBroken,
    OrphanProcess,
    DiskLow,
    MysqlCrash,
    CertificateExpiring,
    SitesUnreadable,
    Leftover,
    /// `core::fsx::write_atomic` temp files a crash left behind — inside the user's own project
    /// folder, where nothing else ever collects them (addendum A7).
    StaleTemp,
    Firewall,
    AllGood,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FixId {
    InstallResolvers,
    TrustCa,
    ApplyFirefoxPolicy,
    EnablePath,
    StartDns,
    RestartDns,
    RestartNginx,
    StopProcess,
    /// Removes the leftovers `CheckId::StaleTemp` reported, through
    /// `core::fsx::sweep_stale_temps`.
    SweepStaleTemps,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Finding {
    pub id: CheckId,
    /// The subject a fix needs: a TLD, a pid, a port, a certificate name, a tool.
    pub key: Option<String>,
    pub severity: Severity,
    pub title: Text,
    pub detail: Text,
    pub fix: Option<FixId>,
    /// True when applying `fix` opens macOS's administrator password dialog.
    pub needs_admin: bool,
    /// A command for the **user** to run. StackPort never runs it.
    pub command: Option<String>,
    /// An in-app route (`"/ssl"`, `"/dns"`, …) the page turns into a "Git" link, so a finding
    /// with no safe automatic fix still leads somewhere with one click. Never an external URL.
    pub link: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SeverityCounts {
    pub ok: usize,
    pub info: usize,
    pub warn: usize,
    pub error: usize,
}

// The builders are `pub(crate)` rather than private: the family files under `doctor/checks/`
// are the only callers, and they are a different module from this one.
impl Finding {
    pub(crate) fn new(
        id: CheckId,
        severity: Severity,
        title: impl Into<Text>,
        detail: impl Into<Text>,
    ) -> Self {
        Self {
            id,
            key: None,
            severity,
            title: title.into(),
            detail: detail.into(),
            fix: None,
            needs_admin: false,
            command: None,
            link: None,
        }
    }
    pub(crate) fn key(mut self, key: impl Into<String>) -> Self {
        self.key = Some(key.into());
        self
    }
    pub(crate) fn fix(mut self, fix: FixId) -> Self {
        self.fix = Some(fix);
        self
    }
    pub(crate) fn admin(mut self) -> Self {
        self.needs_admin = true;
        self
    }
    pub(crate) fn command(mut self, command: Option<String>) -> Self {
        self.command = command;
        self
    }
}

/// Where a finding leads when there is nothing safe to click (controller ruling, 2026-09-17).
/// One exhaustive `match`, applied once in `checks::run`, so a new `CheckId` cannot forget it —
/// the compiler refuses an unhandled variant.
pub(crate) fn link_for(id: CheckId) -> Option<&'static str> {
    match id {
        CheckId::ResolverMissing
        | CheckId::ResolverStale
        | CheckId::ResolverForeign
        | CheckId::DnsNotRunning
        | CheckId::DnsNotAnswering => Some("/dns"),
        CheckId::CaMissing
        | CheckId::CaUntrusted
        | CheckId::CaExpiring
        | CheckId::FirefoxPolicy
        | CheckId::CertificateExpiring => Some("/ssl"),
        CheckId::SitesUnreadable => Some("/sites"),
        CheckId::MysqlCrash => Some("/mysql"),
        CheckId::PathMissing
        | CheckId::PathStale
        | CheckId::PathBroken
        | CheckId::PortConflict
        | CheckId::PortNotListening => Some("/settings"),
        CheckId::OrphanProcess
        | CheckId::DiskLow
        | CheckId::Leftover
        | CheckId::StaleTemp
        | CheckId::Firewall
        | CheckId::AllGood => None,
    }
}

pub fn counts(findings: &[Finding]) -> SeverityCounts {
    let mut out = SeverityCounts::default();
    for f in findings {
        match f.severity {
            Severity::Ok => out.ok += 1,
            Severity::Info => out.info += 1,
            Severity::Warn => out.warn += 1,
            Severity::Error => out.error += 1,
        }
    }
    out
}

#[cfg(test)]
#[path = "finding_tests.rs"]
mod tests;
