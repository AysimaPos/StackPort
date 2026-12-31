//! How a site's identity is derived and which suffixes exist: the normal form of a host name,
//! the allowed/reserved TLD lists, the slug and the stable `id`. Split out of
//! [`crate::sites::validate`], which re-exports all of it, so the form rules stay one file.
use crate::core::config::{routable_tlds, AppConfig};
use crate::sites::model::Site;

/// macOS resolves `*.localhost` itself, so it is always an allowed suffix even when it is not
/// in `config.tlds` — and never gets a resolver file. One definition, owned by the DNS side
/// that acts on it and re-exported here for the site rules that read it.
pub use crate::dns::resolver::BUILTIN_TLD;

/// The routable TLDs (`core::config::routable_tlds` — deduplicated, `localhost` removed) with
/// `localhost` appended last. One definition of "which suffixes exist", shared with
/// `nginx::conf`'s phpMyAdmin names and `ssl::leaf::default_sans`, so they can never drift.
/// `localhost` comes last on purpose: `detect` takes the first entry as the suggested suffix,
/// and a real `.test`-style TLD is the better suggestion.
pub fn allowed_tlds(config: &AppConfig) -> Vec<String> {
    let mut out = routable_tlds(&config.tlds);
    out.push(BUILTIN_TLD.to_string());
    out
}

/// Trim, drop a trailing dot, lower-case — the single normal form every comparison uses.
pub fn normalize_host(raw: &str) -> String {
    raw.trim().trim_end_matches('.').to_ascii_lowercase()
}

/// The longest allowed suffix `host` ends in, with at least one label in front of it.
pub fn tld_of<'a>(host: &str, allowed: &'a [String]) -> Option<&'a str> {
    allowed
        .iter()
        .filter(|tld| host.len() > tld.len() + 1 && host.ends_with(&format!(".{tld}")))
        .max_by_key(|tld| tld.len())
        .map(String::as_str)
}

/// Names StackPort answers to itself; a site may never claim one of them: `localhost`, every
/// bare TLD, and phpMyAdmin under each of them (the same `server_name` list `nginx::conf`
/// builds from `routable_tlds`).
pub fn reserved_hostnames(config: &AppConfig) -> Vec<String> {
    let mut out = vec![BUILTIN_TLD.to_string(), format!("phpmyadmin.{BUILTIN_TLD}")];
    for tld in routable_tlds(&config.tlds) {
        out.push(format!("phpmyadmin.{tld}"));
        out.push(tld);
    }
    out
}

/// Lower-case `[a-z0-9-]`, runs of anything else collapsed to one `-`, no leading/trailing `-`.
pub fn slug(input: &str) -> String {
    let mut out = String::new();
    for ch in input.trim().to_ascii_lowercase().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_string()
}

/// The stable directory-safe id of a site: the domain without its suffix, dots to dashes.
/// `taken` holds the ids already in use; collisions get `-2`, `-3`, …
pub fn site_id(domain: &str, allowed: &[String], taken: &[String]) -> String {
    let host = normalize_host(domain);
    let stem = match tld_of(&host, allowed) {
        Some(tld) => host[..host.len() - tld.len() - 1].to_string(),
        None => host,
    };
    let base = {
        let s = slug(&stem);
        if s.is_empty() {
            "site".to_string()
        } else {
            s
        }
    };
    if !taken.iter().any(|t| t == &base) {
        return base;
    }
    let mut n = 2;
    loop {
        let candidate = format!("{base}-{n}");
        if !taken.iter().any(|t| t == &candidate) {
            return candidate;
        }
        n += 1;
    }
}

/// A suggestion helper for the add form: keeps `candidate` when it is free, otherwise numbers
/// its first label (`shop.test` → `shop-2.test`).
pub fn unique_domain(candidate: &str, existing: &[Site]) -> String {
    let host = normalize_host(candidate);
    let taken = |name: &str| {
        existing
            .iter()
            .any(|s| s.domain == name || s.aliases.iter().any(|a| a == name))
    };
    if !taken(&host) {
        return host;
    }
    let (first, rest) = match host.split_once('.') {
        Some((a, b)) => (a.to_string(), format!(".{b}")),
        None => (host.clone(), String::new()),
    };
    let mut n = 2;
    loop {
        let next = format!("{first}-{n}{rest}");
        if !taken(&next) {
            return next;
        }
        n += 1;
    }
}

#[cfg(test)]
#[path = "naming_tests.rs"]
mod tests;
