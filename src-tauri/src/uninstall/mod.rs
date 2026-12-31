//! Guided uninstall (spec §4.12): plan every step, then run them and report each one.

use crate::core::text::Pair;

pub mod plan;
pub mod run;

/// The last thing the user is told: the `.app` itself is not ours to delete.
pub const FINAL_NOTE: Pair = Pair(
    "StackPort.app'i Çöp Kutusu'na taşıyarak kaldırmayı tamamla.",
    "Finish by moving StackPort.app to the Trash.",
);
