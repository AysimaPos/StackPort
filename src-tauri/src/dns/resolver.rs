//! `/etc/resolver/<tld>`: what is there, installing and removing StackPort's files (the one
//! privileged operation), and asking macOS whether a name resolves.
use std::path::Path;
use std::time::Duration;

use serde::Serialize;

use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::paths::Paths;
use crate::core::text::{msg, Pair, Text};
use crate::privileged::runner::{run_admin_script, AdminScript};
use crate::process::cmd::CommandRunner;

pub const RESOLVER_DIR: &str = "/etc/resolver";
const RESOLVER_SCRIPT: &str = include_str!("../../resources/scripts/resolver.sh");
const DSCACHEUTIL: &str = "/usr/bin/dscacheutil";
/// macOS resolves `*.localhost` itself; it never gets a resolver file.
pub const BUILTIN_TLD: &str = "localhost";
const PROMPT_INSTALL: Pair = Pair(
    "StackPort, yerel alan adlarının (.test gibi) bu Mac'e yönlenmesi için /etc/resolver \
     klasörüne dosya yazacak.",
    "StackPort will write a file to /etc/resolver so that local domains (such as .test) lead to \
     this Mac.",
);
const PROMPT_REMOVE: Pair = Pair(
    "StackPort, /etc/resolver klasöründen kendi yazdığı dosyayı kaldıracak.",
    "StackPort will remove the file it wrote from /etc/resolver.",
);
const FOREIGN_PREVIEW_CHARS: usize = 500;

fn valid_label(label: &str) -> bool {
    let bytes = label.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 63
        && bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
        && bytes[0] != b'-'
        && bytes[bytes.len() - 1] != b'-'
}

/// One DNS label; `local` belongs to mDNS/Bonjour. The script checks the same rule again.
pub fn valid_tld(tld: &str) -> bool {
    valid_label(tld) && tld != "local"
}

pub fn valid_hostname(host: &str) -> bool {
    !host.is_empty() && host.len() <= 253 && host.split('.').all(valid_label)
}

pub fn expected_content(port: u16) -> String {
    format!("nameserver 127.0.0.1\nport {port}\n")
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "state")]
pub enum ResolverState {
    /// StackPort's file, pointing at the current DNS port.
    Ok,
    Missing,
    /// StackPort's own file, written for a *different* DNS port than the configured one — what
    /// `ports.dns` having changed since the install looks like on disk. Ours to rewrite and
    /// ours to remove, unlike [`Self::Foreign`]; `port` is the port the file actually names,
    /// which is the one the script's `remove` has to be given to recognise it.
    Stale {
        port: u16,
    },
    /// Something else wrote this file (Herd/Valet leftovers, an unreadable file). Never removed
    /// by StackPort, and overwritten only when the user explicitly asks for it.
    Foreign {
        content: Text,
    },
    /// `localhost`: resolved by macOS without any file.
    Builtin,
}

/// The DNS port of a file that is byte-for-byte what StackPort writes, whatever port it names.
/// `None` for anything else, including a padded (`port 05300`) or out-of-range number: the
/// round-trip through [`expected_content`] is what makes the returned port the one the script's
/// exact-content `remove` will match.
fn own_port(content: &str) -> Option<u16> {
    content
        .strip_prefix("nameserver 127.0.0.1\nport ")?
        .strip_suffix('\n')?
        .parse::<u16>()
        .ok()
        .filter(|port| *port != 0 && expected_content(*port) == content)
}

pub fn resolver_state(dir: &Path, tld: &str, port: u16) -> ResolverState {
    if tld == BUILTIN_TLD {
        return ResolverState::Builtin;
    }
    match std::fs::read_to_string(dir.join(tld)) {
        Ok(content) if content == expected_content(port) => ResolverState::Ok,
        Ok(content) => match own_port(&content) {
            Some(other) => ResolverState::Stale { port: other },
            None => ResolverState::Foreign {
                content: content
                    .chars()
                    .take(FOREIGN_PREVIEW_CHARS)
                    .collect::<String>()
                    .into(),
            },
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => ResolverState::Missing,
        // Unreadable (permissions) or not UTF-8: something is there, and an install must not
        // silently overwrite it without the user having had a chance to see it first.
        Err(e) => ResolverState::Foreign {
            content: msg!("<okunamadı: {e}>", "<could not be read: {e}>"),
        },
    }
}

fn validate_tlds(tlds: &[String]) -> AppResult<()> {
    if let Some(bad) = tlds.iter().find(|t| !valid_tld(t)) {
        return Err(
            AppError::invalid(msg!("Geçersiz TLD: {bad}", "Invalid TLD: {bad}")).hint(msg!(
                "Küçük harf, rakam ve tire kullan; 'local' mDNS için ayrılmıştır",
                "Use lower-case letters, digits and hyphens; 'local' is reserved for mDNS"
            )),
        );
    }
    Ok(())
}

fn build_args(action: &str, port: u16, tlds: Vec<String>) -> Option<Vec<String>> {
    if tlds.is_empty() {
        return None;
    }
    let mut args = vec![action.to_string(), port.to_string()];
    args.extend(tlds);
    Some(args)
}

fn run(
    runner: &dyn CommandRunner,
    paths: &Paths,
    args: Option<Vec<String>>,
    prompt: Pair,
) -> AppResult<()> {
    let Some(args) = args else { return Ok(()) };
    let script = AdminScript {
        file_name: "resolver.sh",
        body: RESOLVER_SCRIPT,
    };
    run_admin_script(runner, paths, &script, &args, &prompt.to_string()).map(|_| ())
}

/// Writes StackPort's resolver file, at the current `port`, for every TLD in `tlds` — one
/// password prompt for the whole batch. Every state is overwritten the same way: a
/// [`ResolverState::Missing`] file is created, a [`ResolverState::Stale`] one (ours, at an
/// older port) is corrected, and a [`ResolverState::Foreign`] one is replaced — which is why
/// callers decide *which* TLDs to pass rather than leaving the choice here.
pub fn install(
    runner: &dyn CommandRunner,
    paths: &Paths,
    port: u16,
    tlds: &[String],
) -> AppResult<()> {
    validate_tlds(tlds)?;
    let needed: Vec<String> = tlds.iter().filter(|t| *t != BUILTIN_TLD).cloned().collect();
    run(
        runner,
        paths,
        build_args("add", port, needed),
        PROMPT_INSTALL,
    )
}

/// Removes the resolver files of `tlds` that are provably StackPort's own — `ResolverState::Ok`
/// (the current port) and `ResolverState::Stale` (ours, written for an older `ports.dns`). A
/// [`ResolverState::Foreign`] file is never removed, so it is filtered out here and the user is
/// never asked for a password over it; the script re-checks the same thing on its own.
///
/// One admin call per distinct port, because the script's `remove` deletes only content that
/// matches the single port it is given — normally exactly one call, for the current port.
///
/// `dir` is a parameter so callers (and tests) can point it at a directory of their own instead
/// of the real `/etc/resolver`, which tests must never touch; `commands::dns` passes
/// [`RESOLVER_DIR`] here directly so its own blocking body stays testable the same way.
pub(crate) fn uninstall_in(
    runner: &dyn CommandRunner,
    paths: &Paths,
    dir: &Path,
    port: u16,
    tlds: &[String],
) -> AppResult<()> {
    validate_tlds(tlds)?;
    let mut batches: Vec<(u16, Vec<String>)> = Vec::new();
    for tld in tlds.iter().filter(|t| *t != BUILTIN_TLD) {
        let file_port = match resolver_state(dir, tld, port) {
            ResolverState::Ok => port,
            ResolverState::Stale { port: stale } => stale,
            _ => continue,
        };
        match batches.iter_mut().find(|(p, _)| *p == file_port) {
            Some((_, batch)) => batch.push(tld.clone()),
            None => batches.push((file_port, vec![tld.clone()])),
        }
    }
    for (file_port, batch) in batches {
        run(
            runner,
            paths,
            build_args("remove", file_port, batch),
            PROMPT_REMOVE,
        )?;
    }
    Ok(())
}

/// Does macOS itself (resolver files, caches — what browsers without DoH see) send `host` to
/// 127.0.0.1? Only an `A` answer of exactly `127.0.0.1` counts: StackPort's own DNS server
/// always answers `A` for names under its TLDs, so anything else means the name isn't actually
/// routed to us (yet).
pub fn system_resolves(runner: &dyn CommandRunner, host: &str) -> AppResult<bool> {
    if !valid_hostname(host) {
        return Err(AppError::invalid(msg!(
            "Geçersiz alan adı: {host}",
            "Invalid host name: {host}"
        )));
    }
    let args: Vec<String> = ["-q", "host", "-a", "name", host]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let out = runner.run(DSCACHEUTIL, &args, None, Duration::from_secs(10))?;
    if !out.success() {
        return Err(AppError::new(
            ErrorKind::ProcessFailed,
            msg!(
                "dscacheutil çalıştırılamadı",
                "dscacheutil could not be run"
            ),
        )
        .details(out.stderr));
    }
    Ok(out
        .stdout
        .lines()
        .any(|line| line.trim() == "ip_address: 127.0.0.1"))
}

#[cfg(test)]
#[path = "resolver_install_tests.rs"]
mod install_tests;
#[cfg(test)]
#[path = "resolver_script_remove_tests.rs"]
mod script_remove_tests;
#[cfg(test)]
#[path = "resolver_script_tests.rs"]
mod script_tests;
#[cfg(test)]
#[path = "resolver_state_tests.rs"]
mod state_tests;
