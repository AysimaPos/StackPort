//! The marked PATH block in the shell startup files.
use crate::core::text::msg;
use crate::doctor::facts::Facts;
use crate::doctor::finding::{CheckId, Finding, FixId, Severity};
use crate::shell::path::BlockState;

pub(super) fn path_findings(facts: &Facts, out: &mut Vec<Finding>) {
    for file in &facts.path_files {
        match &file.state {
            BlockState::Ok => {}
            BlockState::Missing => out.push(
                Finding::new(
                    CheckId::PathMissing,
                    match facts.path_integration_wanted {
                        true => Severity::Warn,
                        false => Severity::Info,
                    },
                    msg!(
                        "Terminal PATH entegrasyonu kapalı",
                        "Terminal PATH integration is off"
                    ),
                    msg!(
                        "{} içinde StackPort bloğu yok; php, composer ve node komutları \
                         terminalde bulunmaz.",
                        "{} has no StackPort block; the terminal does not find the php, composer \
                         and node commands.",
                        file.path
                    ),
                )
                .key(file.path.clone())
                .fix(FixId::EnablePath),
            ),
            BlockState::Stale { root } => out.push(
                Finding::new(
                    CheckId::PathStale,
                    Severity::Warn,
                    msg!(
                        "PATH bloğu başka bir StackPort klasörünü gösteriyor",
                        "The PATH block points to another StackPort folder"
                    ),
                    msg!(
                        "{} içindeki blok {root} klasörünü ekliyor.",
                        "The block in {} adds the folder {root}.",
                        file.path
                    ),
                )
                .key(file.path.clone())
                .fix(FixId::EnablePath),
            ),
            BlockState::Broken => out.push(
                Finding::new(
                    CheckId::PathBroken,
                    Severity::Warn,
                    msg!("PATH bloğu bozuk", "The PATH block is damaged"),
                    msg!(
                        "{} içindeki StackPort işaretleri eşleşmiyor; StackPort bu dosyayı \
                         değiştirmez.",
                        "The StackPort markers in {} do not match; StackPort does not change this \
                         file.",
                        file.path
                    ),
                )
                .key(file.path.clone()),
            ),
            // Same check, same "StackPort will not touch this file" verdict, and deliberately no
            // fix: `shell::path::write_target` refuses to replace a broken link with a regular
            // file, so an offered "aç" could only ever fail (Plan 07, Task 3).
            BlockState::BrokenLink => out.push(
                Finding::new(
                    CheckId::PathBroken,
                    Severity::Warn,
                    msg!(
                        "Kabuk dosyası kırık bir bağlantı",
                        "The shell file is a broken link"
                    ),
                    msg!(
                        "{} bir sembolik bağlantı ve hedefi yok; StackPort bu dosyaya yazmaz.",
                        "{} is a symbolic link without a target; StackPort does not write to this \
                         file.",
                        file.path
                    ),
                )
                .key(file.path.clone()),
            ),
        }
    }
}

#[cfg(test)]
#[path = "shell_tests.rs"]
mod tests;
