//! Disk, the MySQL crash marker and an unreadable site list.
use crate::core::text::msg;
use crate::doctor::facts::Facts;
use crate::doctor::finding::{CheckId, Finding, FixId, Severity};

/// Under this much free space, installing anything is a gamble (spec §6 "disk dolu").
const LOW_DISK_BYTES: u64 = 2 * 1024 * 1024 * 1024;

/// How many leftover paths the detail names before it stops; the count carries the rest.
const SAMPLE: usize = 3;

pub(super) fn storage_findings(facts: &Facts, out: &mut Vec<Finding>) {
    if facts.disk_free_bytes > 0 && facts.disk_free_bytes < LOW_DISK_BYTES {
        out.push(Finding::new(
            CheckId::DiskLow,
            Severity::Warn,
            msg!("Diskte yer azalıyor", "The disk is running out of space"),
            msg!(
                "{} MB boş alan kaldı; kurulumlar için en az 3 GB önerilir.",
                "{} MB are free; at least 3 GB are recommended for installs.",
                facts.disk_free_bytes / (1024 * 1024)
            ),
        ));
    }
    if let Some(line) = &facts.mysql_crash {
        out.push(Finding::new(
            CheckId::MysqlCrash,
            Severity::Info,
            msg!(
                "MySQL son açılışta kurtarma yaptı",
                "MySQL recovered from a crash at its last start"
            ),
            line.clone(),
        ));
    }
    if !facts.stale_temps.is_empty() {
        // Litter, not breakage — nothing is broken while these sit there — but they land inside
        // the user's own project folder, where they show up in `git status` and nothing else
        // ever collects them. One click runs `core::fsx::sweep_stale_temps` over the same
        // directories these were found in (addendum A7).
        let sample: Vec<String> = facts
            .stale_temps
            .iter()
            .take(SAMPLE)
            .map(|p| p.display().to_string())
            .collect();
        out.push(
            Finding::new(
                CheckId::StaleTemp,
                Severity::Info,
                msg!(
                    "Yarım kalmış geçici dosyalar var",
                    "There are unfinished temporary files"
                ),
                msg!(
                    "{} dosya yazılırken kesilmiş ve geride kalmış: {}. Temizlemek güvenli.",
                    "Files cut off while being written and left behind: {} ({}). They are safe to \
                     clean up.",
                    facts.stale_temps.len(),
                    sample.join(", ")
                ),
            )
            .fix(FixId::SweepStaleTemps),
        );
    }
    if let Some(reason) = &facts.sites_error {
        out.push(Finding::new(
            CheckId::SitesUnreadable,
            Severity::Error,
            msg!("Site listesi okunamıyor", "The site list cannot be read"),
            msg!(
                "{reason} — config/sites.json elle düzeltilebilir ya da backups/config/sites \
                 altındaki en son kopyadan geri alınabilir. StackPort okuyamadığı bu dosyayı \
                 kendiliğinden değiştirmez.",
                "{reason} — config/sites.json can be fixed by hand or restored from the latest \
                 copy in backups/config/sites. StackPort does not change a file it cannot read."
            ),
        ));
    }
}

#[cfg(test)]
#[path = "storage_tests.rs"]
mod tests;
