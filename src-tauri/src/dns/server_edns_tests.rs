//! EDNS(0) and multi-question packets: what [`super::answer`] does with an OPT pseudo-record in
//! the additional section, and with a question section that is not exactly one question long.
//!
//! Separate from `server_tests.rs` because that file already carries the single-question and
//! listener tests and both would otherwise cross the size limit (CLAUDE.md §4.1).
use super::*;
use simple_dns::rdata::OPT;
use simple_dns::{Name, Packet, Question, CLASS, RCODE, TYPE};

fn tlds() -> Vec<String> {
    vec!["test".to_string()]
}

fn question(name: &str) -> Question<'static> {
    Question::new(
        Name::new(name)
            .unwrap_or_else(|e| panic!("{name}: {e}"))
            .into_owned(),
        TYPE::A.into(),
        CLASS::IN.into(),
        false,
    )
}

/// A query carrying however many questions, with an optional EDNS payload size.
fn query(id: u16, names: &[&str], udp_payload: Option<u16>) -> Vec<u8> {
    let mut packet = Packet::new_query(id);
    for name in names {
        packet.questions.push(question(name));
    }
    if let Some(udp_packet_size) = udp_payload {
        *packet.opt_mut() = Some(OPT {
            opt_codes: Vec::new(),
            udp_packet_size,
            version: 0,
        });
    }
    packet.build_bytes_vec().unwrap()
}

/// RFC 6891: a responder that gets an OPT MUST send one back. The size is clamped to 1232 —
/// the DNS flag-day recommendation — so a client advertising a jumbo buffer is not told
/// StackPort would ever send one.
#[test]
fn an_opt_record_is_echoed_with_a_clamped_payload_size() {
    for (asked, answered) in [(4096u16, 1232u16), (512, 512), (1232, 1232)] {
        let bytes = answer(&query(1, &["shop.test"], Some(asked)), &tlds()).unwrap();
        let reply = Packet::parse(&bytes).unwrap();
        let opt = reply
            .opt()
            .unwrap_or_else(|| panic!("{asked}: no OPT back"));
        assert_eq!(opt.udp_packet_size, answered, "asked for {asked}");
        assert_eq!(opt.version, 0, "EDNS version 0");
        assert!(opt.opt_codes.is_empty(), "no option is echoed back");
        assert_eq!(reply.rcode(), RCODE::NoError, "extended RCODE 0");
        assert_eq!(reply.answers.len(), 1, "and it is still answered");
    }
}

#[test]
fn a_query_without_opt_is_answered_without_one() {
    let bytes = answer(&query(2, &["shop.test"], None), &tlds()).unwrap();
    let reply = Packet::parse(&bytes).unwrap();
    assert!(reply.opt().is_none(), "no OPT was asked for");
    assert_eq!(reply.answers.len(), 1);
}

#[test]
fn a_two_question_packet_is_answered_for_both_owned_names() {
    let bytes = answer(&query(3, &["shop.test", "admin.test"], None), &tlds()).unwrap();
    let reply = Packet::parse(&bytes).unwrap();
    assert_eq!(reply.rcode(), RCODE::NoError);
    assert_eq!(reply.questions.len(), 2, "both questions are echoed");
    assert_eq!(reply.answers.len(), 2, "and both are answered");
    let names: Vec<String> = reply
        .answers
        .iter()
        .map(|record| record.name.to_string())
        .collect();
    assert_eq!(names, vec!["shop.test", "admin.test"]);
}

/// A name outside the configured TLDs contributes nothing: it is neither answered nor turned
/// into an error for the questions StackPort really does own.
#[test]
fn a_packet_mixing_an_owned_and_a_foreign_name_answers_only_the_owned_one() {
    let bytes = answer(&query(4, &["example.com", "shop.test"], None), &tlds()).unwrap();
    let reply = Packet::parse(&bytes).unwrap();
    assert_eq!(reply.rcode(), RCODE::NoError);
    assert_eq!(reply.answers.len(), 1);
    assert_eq!(reply.answers[0].name.to_string(), "shop.test");
}

#[test]
fn a_packet_with_only_foreign_names_is_refused() {
    let bytes = answer(&query(5, &["example.com", "example.org"], None), &tlds()).unwrap();
    let reply = Packet::parse(&bytes).unwrap();
    assert_eq!(reply.rcode(), RCODE::Refused);
    assert!(reply.answers.is_empty());
    assert!(!reply.has_flags(PacketFlag::AUTHORITATIVE_ANSWER));
}

/// A query with an empty question section is malformed, not "nothing to do": FORMERR says so
/// instead of leaving the resolver to guess from an empty NOERROR.
#[test]
fn a_packet_with_no_question_is_formerr() {
    let bytes = answer(&query(6, &[], None), &tlds()).unwrap();
    let reply = Packet::parse(&bytes).unwrap();
    assert_eq!(reply.rcode(), RCODE::FormatError);
    assert!(reply.answers.is_empty());
}

/// The echo survives the packet that has nothing to answer: a resolver that sent EDNS still
/// gets its OPT back with the REFUSED, which is what tells it the server speaks EDNS at all.
#[test]
fn a_refused_packet_still_carries_the_opt_back() {
    let bytes = answer(&query(7, &["example.com"], Some(4096)), &tlds()).unwrap();
    let reply = Packet::parse(&bytes).unwrap();
    assert_eq!(reply.rcode(), RCODE::Refused);
    assert_eq!(reply.opt().map(|o| o.udp_packet_size), Some(1232));
}

/// Review fix round 1, M1: a negotiated payload size that nothing enforces is not a
/// negotiation. A reply that does not fit comes back empty with TC set, which is the resolver's
/// cue to ask again over TCP — where the same questions are answered in full.
#[test]
fn a_reply_over_the_advertised_size_is_truncated_with_tc() {
    // Eight questions with long names: the answers push the reply past the 512 bytes a query
    // without EDNS may be sent.
    let names: Vec<String> = (0..8)
        .map(|i| format!("{}{i}.acmestore.test", "shop-branch-longer-name".repeat(2)))
        .collect();
    let borrowed: Vec<&str> = names.iter().map(String::as_str).collect();
    let bytes = answer(&query(11, &borrowed, None), &tlds()).unwrap();
    let reply = Packet::parse(&bytes).unwrap();

    assert!(
        reply.has_flags(PacketFlag::TRUNCATION),
        "TC says why the answer section is empty"
    );
    assert!(reply.answers.is_empty(), "nothing is half-sent");
    assert_eq!(reply.rcode(), RCODE::NoError, "TC is not an error");
    assert_eq!(reply.questions.len(), 8, "the questions are still echoed");

    // The same packet over TCP is answered in full: there is no 512-byte limit there, and the
    // 2-byte length prefix carries up to 64 KiB.
    let over_tcp = answer_tcp(&query(11, &borrowed, None), &tlds()).unwrap();
    let tcp_reply = Packet::parse(&over_tcp).unwrap();
    assert!(!tcp_reply.has_flags(PacketFlag::TRUNCATION));
    assert_eq!(tcp_reply.answers.len(), 8);
}

/// The EDNS size is the limit when the client offered one — a bigger buffer means a bigger
/// answer, not a truncated one.
#[test]
fn a_bigger_advertised_buffer_carries_the_same_answer_whole() {
    let names: Vec<String> = (0..8)
        .map(|i| format!("{}{i}.acmestore.test", "shop-branch-longer-name".repeat(2)))
        .collect();
    let borrowed: Vec<&str> = names.iter().map(String::as_str).collect();
    let bytes = answer(&query(12, &borrowed, Some(4096)), &tlds()).unwrap();
    let reply = Packet::parse(&bytes).unwrap();
    assert!(
        !reply.has_flags(PacketFlag::TRUNCATION),
        "{} bytes",
        bytes.len()
    );
    assert_eq!(reply.answers.len(), 8);
}
