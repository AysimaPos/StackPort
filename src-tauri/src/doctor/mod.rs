//! System doctor: gather facts, judge them, offer the fixes that are safe (spec §4.11).
//!
//! Split by family so no file crosses the ~300-line rule: `facts/` asks the machine,
//! `checks/` judges the answers, `finding.rs` is the wire shape the two share, `fixes.rs`
//! is the one repair with rules of its own. Everything a caller outside this module needs is
//! re-exported here, so the internal layout can change without touching `commands/doctor.rs`.
pub mod checks;
pub mod facts;
pub mod finding;
pub mod fixes;

pub use checks::run;
pub use facts::{brew_candidates, firefox_app_in, gather, DoctorCtx, Facts};
pub use finding::{counts, CheckId, Finding, FixId, Severity, SeverityCounts};
