//! How much room an install needs, and whether the volume has it (spec §3.2).

use std::path::Path;

use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::text::msg;
use crate::installer::manifest::VersionManifest;

/// Free bytes required before a package of `size` bytes is installed: the archive itself, the
/// tree it expands into, and room to spare for the copy in between.
pub fn required_free_bytes(size: u64) -> u64 {
    size.saturating_mul(3)
}

/// The asset the check is sized against. A package with several assets downloads and extracts
/// them one at a time, so the peak requirement is the biggest single asset, not their sum.
/// `None` when the manifest pins no size at all — an unknown size is not a zero-byte one, and a
/// guess would refuse installs on a volume that has plenty of room.
pub fn largest_asset_size(vm: &VersionManifest) -> Option<u64> {
    vm.assets.values().filter_map(|a| a.size).max()
}

/// `1.5 GB`, `12.0 MB`, `900 B` — for the message only, so decimal units (what Finder and `df`
/// show the user) rather than powers of two.
fn human_bytes(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if bytes < 1000 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64 / 1000.0;
    let mut unit = UNITS[0];
    for next in UNITS.iter().skip(1) {
        if value < 1000.0 {
            break;
        }
        value /= 1000.0;
        unit = next;
    }
    format!("{value:.1} {unit}")
}

/// The seam the guard goes through: the install job passes the real
/// [`crate::commands::system::disk_free_bytes`], a test passes a fixed number, so no test ever
/// shells out to `df`.
pub fn preflight_disk(root: &Path, need: u64, free: u64) -> AppResult<()> {
    // `disk_free_bytes` answers 0 when it could not tell at all — `df` failed to spawn, or printed
    // something its parser did not recognise. Unknown room is not zero room, and this module
    // already says so about the other side of the comparison: refusing every MySQL, Composer and
    // Node install on a `df` hiccup is worse than letting one fail while it writes.
    if free == 0 {
        log::warn!(
            "free space on {} could not be read; the disk guard is skipped",
            root.display()
        );
        return Ok(());
    }
    if free >= need {
        return Ok(());
    }
    log::warn!(
        "install refused on {}: {need} bytes needed, {free} free",
        root.display()
    );
    Err(AppError::new(
        ErrorKind::DiskFull,
        msg!(
            "Disk alanı yetersiz: {} gerekiyor, {} boş",
            "Not enough disk space: {} needed, {} free",
            human_bytes(need),
            human_bytes(free)
        ),
    )
    .hint(msg!(
        "Kurulum arşivi açılırken paket boyutunun üç katı kadar yer gerekir.",
        "Unpacking an archive needs up to three times the size of the package."
    )))
}
