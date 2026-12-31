//! Processes StackPort started but no longer supervises.
use crate::core::text::msg;
use crate::doctor::facts::Facts;
use crate::doctor::finding::{CheckId, Finding, FixId, Severity};

pub(super) fn process_findings(facts: &Facts, out: &mut Vec<Finding>) {
    for orphan in &facts.orphans {
        out.push(
            Finding::new(
                CheckId::OrphanProcess,
                Severity::Warn,
                msg!(
                    "StackPort dışında kalmış süreç",
                    "A process left outside StackPort"
                ),
                format!("pid {} — {}", orphan.pid, orphan.exe),
            )
            .key(orphan.pid.to_string())
            .fix(FixId::StopProcess),
        );
    }
}
