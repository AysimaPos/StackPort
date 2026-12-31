use super::*;

/// Every id the doctor can emit has a deliberate answer — `link_for`'s `match` is exhaustive,
/// so this is really a guard on the route strings themselves.
#[test]
fn every_route_link_for_hands_out_is_an_in_app_route() {
    for id in [
        CheckId::PortConflict,
        CheckId::PortNotListening,
        CheckId::ResolverMissing,
        CheckId::ResolverStale,
        CheckId::ResolverForeign,
        CheckId::DnsNotRunning,
        CheckId::DnsNotAnswering,
        CheckId::CaMissing,
        CheckId::CaUntrusted,
        CheckId::CaExpiring,
        CheckId::FirefoxPolicy,
        CheckId::PathMissing,
        CheckId::PathStale,
        CheckId::PathBroken,
        CheckId::OrphanProcess,
        CheckId::DiskLow,
        CheckId::MysqlCrash,
        CheckId::CertificateExpiring,
        CheckId::SitesUnreadable,
        CheckId::Leftover,
        CheckId::StaleTemp,
        CheckId::Firewall,
        CheckId::AllGood,
    ] {
        if let Some(route) = link_for(id) {
            assert!(route.starts_with('/'), "{id:?} -> {route}");
            assert!(
                ["/ssl", "/dns", "/sites", "/mysql", "/settings"].contains(&route),
                "{id:?} -> {route} is not a route the router knows"
            );
        }
    }
    assert!(link_for(CheckId::AllGood).is_none());
}

#[test]
fn a_bare_finding_serialises_with_every_optional_field_null() {
    let json = serde_json::to_value(Finding::new(
        CheckId::DiskLow,
        Severity::Warn,
        "Diskte yer azalıyor",
        "x",
    ))
    .unwrap();
    assert_eq!(json["id"], "diskLow");
    assert_eq!(json["severity"], "warn");
    for optional in ["key", "fix", "command", "link"] {
        assert!(json[optional].is_null(), "{optional}");
    }
    assert_eq!(json["needsAdmin"], false);
}
