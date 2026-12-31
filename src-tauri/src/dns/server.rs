//! DNS packet answering and the UDP/TCP listeners. `answer` is pure; `serve` owns the sockets
//! and returns — dropping them, which frees the port at once — when told to shut down.
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::time::Duration;

use simple_dns::rdata::{RData, A, AAAA, OPT};
use simple_dns::{
    Name, Packet, PacketFlag, Question, ResourceRecord, CLASS, OPCODE, QTYPE, RCODE, TYPE,
};

/// The listeners live next door (CLAUDE.md §4.1) and are re-exported here, so
/// `dns::server::{bind, serve}` stay the paths `dns::service` and the tests name.
#[path = "server_listen.rs"]
mod listen;
pub use listen::*;

pub const TTL: u32 = 60;
const PROBE_TIMEOUT: Duration = Duration::from_secs(1);
const PROBE_ID: u16 = 0x5350;
/// The largest UDP payload StackPort will ever advertise in an EDNS answer: the 2020 DNS
/// flag-day recommendation, small enough never to be fragmented on the way back.
const MAX_EDNS_PAYLOAD: u16 = 1232;
/// RFC 6891 §6.2.3: a requestor's payload size below 512 is treated as 512.
const MIN_EDNS_PAYLOAD: u16 = 512;
/// What a query without EDNS may be answered with over UDP (RFC 1035 §4.2.1).
const CLASSIC_UDP_PAYLOAD: u16 = 512;

/// The reply for one query, or `None` when the packet cannot be parsed (it is dropped).
/// Names equal to or under one of `tlds` get 127.0.0.1 / ::1; every other name is REFUSED so
/// the system resolver moves on instead of caching a wrong answer. Anything that is not a
/// standard QUERY (NOTIFY, UPDATE, …) is answered NOTIMP: those are other protocols, and
/// pretending to implement them would be worse than saying so.
///
/// **Every** question StackPort owns is answered, not just the first: a packet may carry more
/// than one, and a resolver that gets a single answer back for two questions has been told
/// something untrue about the second. A question for a foreign name contributes nothing, and a
/// packet in which *no* question is ours is REFUSED as a whole. No question at all is FORMERR:
/// that packet is malformed, not empty.
///
/// An EDNS(0) query is answered with an OPT of its own — see [`echo_opt`].
///
/// Replies are name-compressed: the answer record repeats the question's name, and a long
/// name would otherwise push a single-record UDP reply past 500 bytes. A reply that still does
/// not fit the datagram the client said it can take comes back **empty with TC set**
/// ([`fit_or_truncate`]); [`answer_tcp`] is the same answer without that limit.
pub fn answer(query: &[u8], tlds: &[String]) -> Option<Vec<u8>> {
    reply_for(query, tlds, true)
}

/// The same reply for a query that arrived over TCP, where the UDP payload size is not a limit:
/// the 2-byte length prefix carries up to 64 KiB, and TCP is exactly where a resolver goes
/// *after* it is told TC. Truncating here would send it round the loop again.
pub(crate) fn answer_tcp(query: &[u8], tlds: &[String]) -> Option<Vec<u8>> {
    reply_for(query, tlds, false)
}

fn reply_for(query: &[u8], tlds: &[String], limited: bool) -> Option<Vec<u8>> {
    let request = Packet::parse(query).ok()?;
    let recursion_desired = request.has_flags(PacketFlag::RECURSION_DESIRED);
    let edns = echo_opt(&request);
    // `into_reply` keeps the question section, which is exactly the required echo.
    let mut reply = request.into_reply();
    reply.answers.clear();
    reply.name_servers.clear();
    reply.additional_records.clear();
    // `into_reply` replaces the header, and the OPT lives in it — so it is put back here
    // deliberately rather than surviving on its own.
    *reply.opt_mut() = edns;
    if recursion_desired {
        reply.set_flags(PacketFlag::RECURSION_DESIRED);
    }
    let limit = limited.then(|| payload_limit(&reply));
    if reply.opcode() != OPCODE::StandardQuery {
        *reply.rcode_mut() = RCODE::NotImplemented;
        return fit_or_truncate(reply, limit);
    }
    if reply.questions.is_empty() {
        *reply.rcode_mut() = RCODE::FormatError;
        return fit_or_truncate(reply, limit);
    }
    // Collected first: the answers are pushed into the same packet the questions are read from.
    let ours: Vec<Question> = reply
        .questions
        .iter()
        .filter(|q| is_ours(&q.qname, tlds))
        .cloned()
        .collect();
    if ours.is_empty() {
        *reply.rcode_mut() = RCODE::Refused;
        return fit_or_truncate(reply, limit);
    }
    reply.set_flags(PacketFlag::AUTHORITATIVE_ANSWER);
    *reply.rcode_mut() = RCODE::NoError;
    for question in ours {
        // A type we do not serve is NOERROR with no record for that question, never an error
        // for the whole packet.
        if let Some(rdata) = loopback_rdata(question.qtype) {
            reply
                .answers
                .push(ResourceRecord::new(question.qname, CLASS::IN, TTL, rdata));
        }
    }
    fit_or_truncate(reply, limit)
}

/// How many bytes this reply may take on the wire: what the client's OPT advertised (already
/// clamped by [`echo_opt`]), or RFC 1035's 512 for a query that offered none.
fn payload_limit(reply: &Packet<'_>) -> usize {
    reply
        .opt()
        .map(|opt| opt.udp_packet_size)
        .unwrap_or(CLASSIC_UDP_PAYLOAD) as usize
}

/// Serialises the reply, and — when it does not fit `limit` — sends the header, the questions
/// and TC instead of the answers, which is the resolver's cue to ask again over TCP.
///
/// Dropping the answer section is what actually makes it fit: the questions are echoed from the
/// query, so a client that could send them can receive them back. A question section that is
/// somehow still over the limit goes out anyway, with TC — there is nothing else truthful to
/// send, and the alternative is no answer at all.
fn fit_or_truncate(mut reply: Packet<'_>, limit: Option<usize>) -> Option<Vec<u8>> {
    let bytes = reply.build_bytes_vec_compressed().ok()?;
    match limit {
        Some(limit) if bytes.len() > limit => {
            reply.answers.clear();
            reply.name_servers.clear();
            reply.set_flags(PacketFlag::TRUNCATION);
            reply.build_bytes_vec_compressed().ok()
        }
        _ => Some(bytes),
    }
}

fn loopback_rdata(qtype: QTYPE) -> Option<RData<'static>> {
    match qtype {
        QTYPE::TYPE(TYPE::A) => Some(RData::A(A {
            address: Ipv4Addr::LOCALHOST.into(),
        })),
        QTYPE::TYPE(TYPE::AAAA) => Some(RData::AAAA(AAAA {
            address: Ipv6Addr::LOCALHOST.into(),
        })),
        _ => None, // NOERROR with an empty answer section
    }
}

/// The OPT pseudo-record a reply carries, given the query's: RFC 6891 says a responder that
/// receives one MUST send one back, and a resolver that gets no OPT back downgrades to plain
/// DNS for every later query.
///
/// The pinned simple-dns (0.12) exposes it as [`Packet::opt`] / [`Packet::opt_mut`] — there is
/// no `set_opt` — and its `OPT` models only the payload size, the version and the options. The
/// DO bit is not modelled at all (the parser skips the flag octets and `OPT::encode_ttl` writes
/// them as zero), so every reply goes out with DO clear. That is the honest answer: StackPort
/// signs nothing, and DO in a response means "I understand DNSSEC".
///
/// No option is echoed back: an option we do not implement is ignored, not repeated. The
/// extended RCODE follows the reply's own RCODE, which the caller sets afterwards.
fn echo_opt(request: &Packet<'_>) -> Option<OPT<'static>> {
    request.opt().map(|opt| OPT {
        opt_codes: Vec::new(),
        udp_packet_size: opt
            .udp_packet_size
            .clamp(MIN_EDNS_PAYLOAD, MAX_EDNS_PAYLOAD),
        version: 0,
    })
}

fn is_ours(name: &Name, tlds: &[String]) -> bool {
    let lowered = name.to_string().to_ascii_lowercase();
    let lowered = lowered.trim_end_matches('.');
    tlds.iter().any(|tld| {
        let tld = tld.to_ascii_lowercase();
        lowered == tld || lowered.ends_with(&format!(".{tld}"))
    })
}

/// Blocking self-query over UDP. `Some(addresses)` for any well-formed reply carrying our id
/// (empty when the name was refused), `None` when nothing answered within a second.
pub fn probe(port: u16, host: &str) -> Option<Vec<IpAddr>> {
    let name = Name::new(host).ok()?;
    let mut packet = Packet::new_query(PROBE_ID);
    packet.set_flags(PacketFlag::RECURSION_DESIRED);
    packet
        .questions
        .push(Question::new(name, TYPE::A.into(), CLASS::IN.into(), false));
    let bytes = packet.build_bytes_vec().ok()?;
    let socket = std::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).ok()?;
    socket.set_read_timeout(Some(PROBE_TIMEOUT)).ok()?;
    socket.send_to(&bytes, (Ipv4Addr::LOCALHOST, port)).ok()?;
    let mut buf = [0u8; 512];
    let (len, _) = socket.recv_from(&mut buf).ok()?;
    let reply = Packet::parse(&buf[..len]).ok()?;
    if reply.id() != PROBE_ID {
        return None;
    }
    Some(
        reply
            .answers
            .iter()
            .filter_map(|record| match &record.rdata {
                RData::A(a) => Some(IpAddr::V4(Ipv4Addr::from(a.address))),
                _ => None,
            })
            .collect(),
    )
}

#[cfg(test)]
#[path = "server_listen_tests.rs"]
mod listen_tests;
#[cfg(test)]
#[path = "server_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "server_edns_tests.rs"]
mod edns_tests;
