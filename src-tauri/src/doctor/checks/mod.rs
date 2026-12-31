//! Pure: facts in, findings out.
//!
//! One file per family, and `run` is the only way in — the family modules are private, so a
//! caller cannot pick the checks it likes. Everything here is a pure function of [`Facts`]:
//! no filesystem, no processes, no clock.
use crate::core::text::msg;
use crate::doctor::facts::Facts;
use crate::doctor::finding::{link_for, CheckId, Finding, Severity};

mod leftovers;
mod network;
mod processes;
mod shell;
mod storage;
#[cfg(test)]
pub(crate) mod testkit;
#[cfg(test)]
mod tests;
mod trust;

pub fn run(facts: &Facts) -> Vec<Finding> {
    let mut out = Vec::new();
    let silent_port = network::port_findings(facts, &mut out);
    network::resolver_findings(facts, &mut out);
    network::dns_findings(facts, &mut out);
    trust::ssl_findings(facts, &mut out);
    shell::path_findings(facts, &mut out);
    processes::process_findings(facts, &mut out);
    storage::storage_findings(facts, &mut out);
    trust::cert_findings(facts, &mut out);
    leftovers::leftover_findings(facts, &mut out);
    if silent_port {
        out.push(Finding::new(
            CheckId::Firewall,
            Severity::Info,
            msg!(
                "macOS uygulama güvenlik duvarı açık olabilir",
                "The macOS application firewall may be on"
            ),
            msg!(
                "Güvenlik duvarı açıksa nginx için 'gelen bağlantılara izin ver' sorusu çıkar; \
                 izin verilmezse port sessiz kalır.",
                "With the firewall on, macOS asks whether nginx may accept incoming connections; \
                 without permission the port stays silent."
            ),
        ));
    }
    // One place decides where a finding leads, so no group function has to remember.
    for finding in &mut out {
        finding.link = link_for(finding.id).map(str::to_string);
    }
    if !out
        .iter()
        .any(|f| matches!(f.severity, Severity::Warn | Severity::Error))
    {
        out.insert(
            0,
            Finding::new(
                CheckId::AllGood,
                Severity::Ok,
                msg!("Her şey yolunda", "Everything is fine"),
                msg!(
                    "StackPort'un kontrol ettiği her şey beklendiği gibi.",
                    "Everything StackPort checks is as expected."
                ),
            ),
        );
    }
    out
}
