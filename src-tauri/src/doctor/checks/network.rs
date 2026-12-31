//! Ports, resolver files and the DNS server.
use crate::core::text::{msg, Text};
use crate::dns::resolver::ResolverState;
use crate::doctor::facts::{Facts, PortRole};
use crate::doctor::finding::{CheckId, Finding, FixId, Severity};

/// Returns `true` when at least one expected port turned out silent — the whole-report
/// `firewall` note in [`super::run`] hangs off that.
pub(super) fn port_findings(facts: &Facts, out: &mut Vec<Finding>) -> bool {
    let mut silent = false;
    for port in &facts.ports {
        if port.listening && !port.ours {
            let who = port
                .owner
                .as_ref()
                .map(|o| Text::from(format!("{} (pid {})", o.name, o.pid)))
                .unwrap_or_else(|| msg!("bilinmeyen bir süreç", "an unknown process"));
            out.push(
                Finding::new(
                    CheckId::PortConflict,
                    Severity::Error,
                    msg!(
                        "{} portunu başka bir süreç kullanıyor",
                        "Another process is using port {}",
                        port.port
                    ),
                    msg!(
                        "{who}, StackPort'un {} servisi için ayrılmış {} portunu dinliyor. O \
                         süreci durdur ya da Ayarlar'dan başka bir port seç.",
                        "{who} is listening on port {1}, which is set aside for StackPort's {0} \
                         service. Stop that process or pick another port in Settings.",
                        port.role.label(),
                        port.port
                    ),
                )
                .key(port.port.to_string()),
            );
        }
        if port.expected && !port.listening {
            silent = true;
            let fix = match port.role {
                PortRole::Http | PortRole::Https => Some(FixId::RestartNginx),
                PortRole::Dns => Some(FixId::RestartDns),
                PortRole::Mysql => None,
            };
            let mut finding = Finding::new(
                CheckId::PortNotListening,
                Severity::Warn,
                msg!(
                    "{} portu dinlenmiyor",
                    "Nothing listens on port {}",
                    port.port
                ),
                msg!(
                    "{} servisi çalışıyor görünüyor ama {} portunda kimse dinlemiyor. Yeniden \
                     yükleme sırasında port dolu olabilir.",
                    "The {} service looks like it is running, but nothing listens on port {}. The \
                     port may have been busy during a reload.",
                    port.role.label(),
                    port.port
                ),
            )
            .key(port.port.to_string());
            if let Some(fix) = fix {
                finding = finding.fix(fix);
            }
            out.push(finding);
        }
    }
    silent
}

pub(super) fn resolver_findings(facts: &Facts, out: &mut Vec<Finding>) {
    for (tld, state) in &facts.resolvers {
        let finding = match state {
            ResolverState::Ok | ResolverState::Builtin => continue,
            ResolverState::Missing => Finding::new(
                CheckId::ResolverMissing,
                Severity::Warn,
                msg!(
                    ".{tld} için çözümleyici dosyası yok",
                    "No resolver file for .{tld}"
                ),
                msg!(
                    "/etc/resolver/{tld} yok; .{tld} adresleri tarayıcıda açılmaz.",
                    "/etc/resolver/{tld} is missing; .{tld} addresses do not open in the browser."
                ),
            ),
            ResolverState::Stale { port } => Finding::new(
                CheckId::ResolverStale,
                Severity::Warn,
                msg!(
                    "/etc/resolver/{tld} eski DNS portunu gösteriyor",
                    "/etc/resolver/{tld} points to an old DNS port"
                ),
                msg!(
                    "Dosya {port} portunu yazıyor; StackPort'un DNS sunucusu başka bir portta.",
                    "The file says port {port}; StackPort's DNS server is on another port."
                ),
            ),
            ResolverState::Foreign { content } => Finding::new(
                CheckId::ResolverForeign,
                Severity::Warn,
                msg!(
                    "/etc/resolver/{tld} başka bir araca ait",
                    "/etc/resolver/{tld} belongs to another tool"
                ),
                msg!(
                    "Dosyanın içeriği StackPort'un yazdığı içerik değil: {}",
                    "The file does not hold what StackPort writes: {}",
                    content.lines().next().unwrap_or("").trim()
                ),
            ),
        };
        out.push(
            finding
                .key(tld.clone())
                .fix(FixId::InstallResolvers)
                .admin(),
        );
    }
}

pub(super) fn dns_findings(facts: &Facts, out: &mut Vec<Finding>) {
    if !facts.dns_running {
        out.push(
            Finding::new(
                CheckId::DnsNotRunning,
                Severity::Warn,
                msg!(
                    "Yerleşik DNS çalışmıyor",
                    "The built-in DNS server is not running"
                ),
                msg!(
                    "Yerel alan adları ancak StackPort'un DNS sunucusu çalışırken çözülür.",
                    "Local domains only resolve while StackPort's DNS server is running."
                ),
            )
            .fix(FixId::StartDns),
        );
        return;
    }
    if !facts.dns_answers {
        out.push(
            Finding::new(
                CheckId::DnsNotAnswering,
                Severity::Error,
                msg!(
                    "DNS sunucusu yanıt vermiyor",
                    "The DNS server does not answer"
                ),
                msg!(
                    "Servis çalışıyor görünüyor ama kendi sorgumuza cevap vermedi.",
                    "The service looks like it is running, but it did not answer our own query."
                ),
            )
            .fix(FixId::RestartDns),
        );
    }
}

#[cfg(test)]
#[path = "network_tests.rs"]
mod tests;
