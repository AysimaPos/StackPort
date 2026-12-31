//! The CA, Firefox and certificate expiry.
use crate::core::text::msg;
use crate::doctor::facts::Facts;
use crate::doctor::finding::{CheckId, Finding, FixId, Severity};

/// A CA good for less than this is worth mentioning before it bites.
const CA_WARN_DAYS: i64 = 60;
/// Site/default certificates renew themselves under 30 days (spec §4.8); say so when close.
const CERT_WARN_DAYS: i64 = 30;

pub(super) fn ssl_findings(facts: &Facts, out: &mut Vec<Finding>) {
    if !facts.ca_present {
        out.push(
            Finding::new(
                CheckId::CaMissing,
                Severity::Warn,
                msg!("Yerel CA yok", "No local CA"),
                msg!(
                    "HTTPS sertifikalarını imzalayacak bir kök sertifika henüz üretilmedi.",
                    "The root certificate that signs the HTTPS certificates has not been created \
                     yet."
                ),
            )
            .fix(FixId::TrustCa),
        );
    } else if !facts.ca_trusted {
        out.push(
            Finding::new(
                CheckId::CaUntrusted,
                Severity::Warn,
                msg!(
                    "macOS yerel CA'ya güvenmiyor",
                    "macOS does not trust the local CA"
                ),
                msg!(
                    "Tarayıcı sertifika uyarısı gösterir; CA'yı anahtar zincirine eklemek gerekir.",
                    "The browser shows a certificate warning; the CA has to be added to the \
                     keychain."
                ),
            )
            .fix(FixId::TrustCa),
        );
    }
    if let Some(days) = facts.ca_days_left.filter(|d| *d < CA_WARN_DAYS) {
        out.push(Finding::new(
            CheckId::CaExpiring,
            Severity::Info,
            msg!(
                "Yerel CA'nın süresi {days} gün sonra doluyor",
                "The local CA expires in {days} days"
            ),
            msg!(
                "SSL ekranından CA'yı yenileyebilirsin; yenileyince tüm site sertifikaları da \
                 yeniden üretilir.",
                "You can renew the CA on the SSL page; that reissues every site certificate too."
            ),
        ));
    }
    if facts.firefox_installed && facts.ca_present && !facts.firefox_ca_installed {
        out.push(
            Finding::new(
                CheckId::FirefoxPolicy,
                Severity::Info,
                msg!(
                    "Firefox yerel CA'yı tanımıyor",
                    "Firefox does not know the local CA"
                ),
                msg!(
                    "Firefox kendi sertifika deposunu kullanır; policy uygulanınca uyarı kalkar.",
                    "Firefox uses its own certificate store; the warning goes away once the \
                     policy is applied."
                ),
            )
            .fix(FixId::ApplyFirefoxPolicy),
        );
    }
}

/// Split out of the old `resource_findings` so it sits with the rest of the trust family;
/// [`super::run`] still calls it in the documented place, after the storage block.
pub(super) fn cert_findings(facts: &Facts, out: &mut Vec<Finding>) {
    for cert in &facts.certificates {
        if let Some(days) = cert.days_left.filter(|d| *d < CERT_WARN_DAYS) {
            out.push(
                Finding::new(
                    CheckId::CertificateExpiring,
                    Severity::Info,
                    msg!(
                        "{} sertifikasının süresi {days} gün sonra doluyor",
                        "The certificate of {} expires in {days} days",
                        cert.name
                    ),
                    msg!(
                        "SSL ekranından yenileyebilirsin; StackPort açılışta da otomatik yeniler.",
                        "You can renew it on the SSL page; StackPort also renews it when it \
                         starts."
                    ),
                )
                .key(cert.name.clone()),
            );
        }
    }
}

#[cfg(test)]
#[path = "trust_tests.rs"]
mod tests;
