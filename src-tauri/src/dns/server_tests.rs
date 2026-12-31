//! Tests for [`super::server`]: the pure `answer` and the live UDP/TCP listeners.
use super::*;
use simple_dns::{Name, Packet, PacketFlag, Question, CLASS, OPCODE, RCODE, TYPE};
// The listeners live in `server_listen.rs` now (they are re-exported by `super`), so the
// socket types they use are imported here rather than inherited through the glob.

pub(super) fn tlds() -> Vec<String> {
    vec!["test".to_string()]
}

pub(super) fn query(id: u16, name: &str, qtype: TYPE, rd: bool) -> Vec<u8> {
    let mut packet = Packet::new_query(id);
    if rd {
        packet.set_flags(PacketFlag::RECURSION_DESIRED);
    }
    packet.questions.push(Question::new(
        Name::new(name).unwrap(),
        qtype.into(),
        CLASS::IN.into(),
        false,
    ));
    packet.build_bytes_vec().unwrap()
}

#[test]
fn a_record_for_a_name_under_a_configured_tld() {
    let reply_bytes = answer(&query(0x1234, "acmestore.test", TYPE::A, true), &tlds()).unwrap();
    let reply = Packet::parse(&reply_bytes).unwrap();
    assert_eq!(reply.id(), 0x1234);
    assert_eq!(reply.rcode(), RCODE::NoError);
    assert!(reply.has_flags(PacketFlag::AUTHORITATIVE_ANSWER));
    assert!(
        reply.has_flags(PacketFlag::RECURSION_DESIRED),
        "RD is echoed"
    );
    assert_eq!(reply.questions.len(), 1, "the question is echoed");
    assert_eq!(reply.answers.len(), 1);
    assert_eq!(reply.answers[0].ttl, TTL);
    assert!(
        matches!(&reply.answers[0].rdata, RData::A(a) if a.address == u32::from(Ipv4Addr::LOCALHOST))
    );
}

#[test]
fn aaaa_record_for_a_subdomain_and_rd_stays_clear_when_not_asked() {
    let reply_bytes = answer(&query(7, "a.b.acmestore.test", TYPE::AAAA, false), &tlds()).unwrap();
    let reply = Packet::parse(&reply_bytes).unwrap();
    assert!(!reply.has_flags(PacketFlag::RECURSION_DESIRED));
    assert!(
        matches!(&reply.answers[0].rdata, RData::AAAA(a) if a.address == u128::from(Ipv6Addr::LOCALHOST))
    );
}

#[test]
fn the_bare_tld_and_mixed_case_names_are_answered() {
    for name in ["test", "AcMeStOrE.TEST"] {
        let reply_bytes = answer(&query(1, name, TYPE::A, true), &tlds()).unwrap();
        assert_eq!(
            Packet::parse(&reply_bytes).unwrap().answers.len(),
            1,
            "{name}"
        );
    }
}

#[test]
fn other_record_types_are_noerror_with_no_answers() {
    let reply_bytes = answer(&query(2, "acmestore.test", TYPE::MX, true), &tlds()).unwrap();
    let reply = Packet::parse(&reply_bytes).unwrap();
    assert_eq!(reply.rcode(), RCODE::NoError);
    assert!(reply.answers.is_empty());
}

#[test]
fn foreign_names_are_refused_and_never_authoritative() {
    for name in ["example.com", "test.example.com", "nottest", "xtest"] {
        let reply_bytes = answer(&query(3, name, TYPE::A, true), &tlds()).unwrap();
        let reply = Packet::parse(&reply_bytes).unwrap();
        assert_eq!(reply.rcode(), RCODE::Refused, "{name}");
        assert!(reply.answers.is_empty(), "{name}");
        assert!(!reply.has_flags(PacketFlag::AUTHORITATIVE_ANSWER), "{name}");
    }
}

#[test]
fn an_empty_tld_list_refuses_everything() {
    let reply_bytes = answer(&query(4, "acmestore.test", TYPE::A, true), &[]).unwrap();
    assert_eq!(Packet::parse(&reply_bytes).unwrap().rcode(), RCODE::Refused);
}

/// A 255-byte name appears twice in an A reply (question + answer). Uncompressed that is a
/// ~540-byte UDP packet for one address; the pointer form keeps it small.
#[test]
fn a_long_name_is_answered_with_a_compressed_reply_that_still_parses() {
    let long = format!(
        "{}.{}.{}.{}.test",
        "a".repeat(63),
        "b".repeat(63),
        "c".repeat(63),
        "d".repeat(50)
    );
    let bytes = answer(&query(8, &long, TYPE::A, true), &tlds()).unwrap();
    let reply = Packet::parse(&bytes).unwrap();
    assert_eq!(reply.answers.len(), 1);
    assert_eq!(reply.questions[0].qname.to_string(), long);
    let uncompressed = reply.build_bytes_vec().unwrap();
    assert!(
        bytes.len() < uncompressed.len(),
        "compressed {} vs uncompressed {}",
        bytes.len(),
        uncompressed.len()
    );
    assert!(
        bytes.len() < 512,
        "a UDP reply has to stay small: {}",
        bytes.len()
    );
}

/// NOTIFY/UPDATE and friends are other protocols. Answering them NOERROR (let alone
/// authoritatively) would claim StackPort implements them.
#[test]
fn a_non_query_opcode_is_not_implemented() {
    let mut packet = Packet::new_query(9);
    *packet.opcode_mut() = OPCODE::Update;
    packet.questions.push(Question::new(
        Name::new("shop.test").unwrap(),
        TYPE::A.into(),
        CLASS::IN.into(),
        false,
    ));
    let reply_bytes = answer(&packet.build_bytes_vec().unwrap(), &tlds()).unwrap();
    let reply = Packet::parse(&reply_bytes).unwrap();
    assert_eq!(reply.rcode(), RCODE::NotImplemented);
    assert_eq!(reply.opcode(), OPCODE::Update, "the opcode is echoed");
    assert!(reply.answers.is_empty());
    assert!(!reply.has_flags(PacketFlag::AUTHORITATIVE_ANSWER));
}

#[test]
fn malformed_and_empty_packets_are_dropped() {
    assert!(answer(&[], &tlds()).is_none());
    assert!(answer(&[0xde, 0xad, 0xbe], &tlds()).is_none());
}
