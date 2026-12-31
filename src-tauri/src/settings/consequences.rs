//! Pure planner: what does changing these settings actually do to the machine?
//!
//! The Settings page shows this list in a confirm modal *before* it saves, and
//! [`crate::settings::apply`] carries the same list out afterwards. Keeping it pure is what
//! makes "what will this do?" and "what did it do?" provably the same answer.
use serde::{Deserialize, Serialize};

use crate::core::config::AppConfig;
use crate::core::text::{msg, Pair, Text};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ConsequenceKind {
    /// nginx.conf, the default server, phpMyAdmin and every site vhost are written again, and a
    /// running nginx is reloaded.
    NginxRerender,
    /// The built-in `_default` certificate is reissued because its SAN list follows the TLDs.
    ///
    /// **Preview only — nothing applies this** (controller ruling R2). It is produced by
    /// [`plan`] for a hypothetical `tlds` patch, and both of `plan`'s real callers
    /// (`commands::settings::{settings_preview, settings_update}`) run `guard_tld_patch` first,
    /// which refuses every `tlds` patch outright: the TLD list is edited on the DNS page, through
    /// `dns_add_tld`/`dns_remove_tld`, which re-render and reissue on their own and never come
    /// through here. So `settings::apply` has no arm for this kind, deliberately — the one it
    /// used to have was unreachable and reported work nobody had asked for. Routing the DNS verbs
    /// through `plan()` would give that page a confirm modal it has never had, which is a
    /// behaviour change this plan does not make.
    CertificateReissue,
    /// `[mysqld] port` / `[client] port` in the live my.cnf are re-synced.
    MysqlCnfPort,
    /// mysqld is running on the old port and only picks the new one up when it restarts.
    MysqlRestartNeeded,
    /// The in-process DNS server is restarted on the new port.
    DnsRestart,
    /// `/etc/resolver/<tld>` files have to be rewritten — this is the one that asks for a
    /// password.
    ResolverRewrite,
    /// `bin/php` (and the versioned shims) are written again for the new default series.
    PhpShimRerender,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Consequence {
    pub kind: ConsequenceKind,
    /// The concrete subject, ready to show: `"80 → 8080"`, `"test, localdev"`, `"8.3"`.
    pub detail: Text,
    /// True when carrying this out opens macOS's administrator password dialog.
    pub needs_admin: bool,
}

impl Consequence {
    fn plain(kind: ConsequenceKind, detail: impl Into<Text>) -> Self {
        Self {
            kind,
            detail: detail.into(),
            needs_admin: false,
        }
    }
    fn admin(kind: ConsequenceKind, detail: impl Into<Text>) -> Self {
        Self {
            kind,
            detail: detail.into(),
            needs_admin: true,
        }
    }
}

/// What the confirm modal shows when the default PHP is cleared: `bin/php` then follows the
/// newest installed series (`commands::sites_view::fallback_php`).
pub const AUTOMATIC_PHP: Pair = Pair(
    "otomatik (kurulu en yeni sürüm)",
    "automatic (newest installed version)",
);

/// What the planner needs to know about the machine. Gathered by the caller — nothing in here
/// touches the filesystem, so the rules stay testable without a root directory.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConsequenceFacts {
    pub nginx_installed: bool,
    /// Gathered but not a gate, for the same reason as `dns_running` below: the re-render is
    /// announced whether or not nginx is up, and the executor decides whether a reload follows.
    pub nginx_running: bool,
    pub mysql_installed: bool,
    pub mysql_running: bool,
    /// Gathered but deliberately **not** a gate: a `ports.dns` change is announced as a restart
    /// whether or not the server is up, because the new port is what the next start will use
    /// and the resolver files have to follow either way. `settings::apply` no-ops the restart
    /// when it is not running. The field exists so the confirm modal can say so if it ever
    /// wants to; a reviewer seeing it unused in `plan` is seeing it on purpose.
    pub dns_running: bool,
    /// TLDs whose `/etc/resolver/<tld>` file is StackPort's own right now (`Ok` or `Stale`).
    /// `localhost` never has a file, so it is never in here.
    pub installed_resolver_tlds: Vec<String>,
}

pub fn plan(before: &AppConfig, after: &AppConfig, facts: &ConsequenceFacts) -> Vec<Consequence> {
    let mut out = Vec::new();
    let http = before.ports.http != after.ports.http;
    let https = before.ports.https != after.ports.https;
    let tlds = before.tlds != after.tlds;

    if (http || https || tlds) && facts.nginx_installed {
        let mut parts: Vec<Text> = Vec::new();
        if http {
            parts.push(format!("HTTP {} → {}", before.ports.http, after.ports.http).into());
        }
        if https {
            parts.push(format!("HTTPS {} → {}", before.ports.https, after.ports.https).into());
        }
        if tlds {
            parts.push(msg!("uzantılar: {}", "suffixes: {}", after.tlds.join(", ")));
        }
        out.push(Consequence::plain(
            ConsequenceKind::NginxRerender,
            Text::join(&parts, " · "),
        ));
    }
    if tlds {
        out.push(Consequence::plain(
            ConsequenceKind::CertificateReissue,
            after.tlds.join(", "),
        ));
    }
    if before.ports.mysql != after.ports.mysql && facts.mysql_installed {
        out.push(Consequence::plain(
            ConsequenceKind::MysqlCnfPort,
            format!("{} → {}", before.ports.mysql, after.ports.mysql),
        ));
        if facts.mysql_running {
            out.push(Consequence::plain(
                ConsequenceKind::MysqlRestartNeeded,
                msg!(
                    "MySQL {} portunda çalışıyor",
                    "MySQL runs on port {}",
                    before.ports.mysql
                ),
            ));
        }
    }
    if before.ports.dns != after.ports.dns {
        out.push(Consequence::plain(
            ConsequenceKind::DnsRestart,
            format!("{} → {}", before.ports.dns, after.ports.dns),
        ));
        if !facts.installed_resolver_tlds.is_empty() {
            out.push(Consequence::admin(
                ConsequenceKind::ResolverRewrite,
                facts.installed_resolver_tlds.join(", "),
            ));
        }
    }
    if before.default_php != after.default_php {
        // Clearing the default is a change as well: `bin/php` then follows the newest installed
        // series, so the shims are written again either way.
        let detail = after
            .default_php
            .clone()
            .map_or_else(|| AUTOMATIC_PHP.into(), Text::from);
        out.push(Consequence::plain(ConsequenceKind::PhpShimRerender, detail));
    }
    out
}

#[cfg(test)]
#[path = "consequences_tests.rs"]
mod tests;
