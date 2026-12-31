//! What other tools have left behind — reported with the command, never removed.
use crate::core::text::msg;
use crate::doctor::facts::Facts;
use crate::doctor::finding::{CheckId, Finding, Severity};

pub(super) fn leftover_findings(facts: &Facts, out: &mut Vec<Finding>) {
    for leftover in &facts.leftovers {
        out.push(
            Finding::new(
                CheckId::Leftover,
                Severity::Info,
                msg!(
                    "{} kalıntıları bulundu",
                    "Leftovers of {} found",
                    leftover.tool
                ),
                leftover.detail.clone(),
            )
            .key(leftover.tool.clone())
            .command(leftover.command.clone()),
        );
    }
}
