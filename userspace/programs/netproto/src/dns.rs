// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! DNS messages (RFC 1035), as far as resolved(8) and resolvectl(1) look
//! into them (ADR 0193): the header, the one question, and each record's
//! type and time to live, to cache an answer for as long as it may be
//! kept (RFC 2308 for answers that a name or its data is not there) and
//! to age it when it is given out again. Names are compared without
//! regard to case, as DNS compares them. Everything is checked against
//! the message's length: a message that runs out, or a name whose
//! pointers loop, is not a message.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, UdpSocket};
use std::time::{Duration, Instant};

/// The header's length.
pub const HEADER: usize = 12;

/// Header flags. A response, not a query.
pub const QR: u16 = 1 << 15;
/// Truncated: the answer did not fit.
pub const TC: u16 = 1 << 9;
/// Recursion desired.
pub const RD: u16 = 1 << 8;
/// Recursion available.
pub const RA: u16 = 1 << 7;
/// Authentic data: the server checked its DNSSEC signatures.
pub const AD: u16 = 1 << 5;
/// Checking disabled: the client checks DNSSEC itself.
pub const CD: u16 = 1 << 4;

/// Response codes. No error.
pub const NOERROR: u16 = 0;
/// The query was malformed.
pub const FORMERR: u16 = 1;
/// The server failed.
pub const SERVFAIL: u16 = 2;
/// No such name.
pub const NXDOMAIN: u16 = 3;
/// The server refused.
pub const REFUSED: u16 = 5;

/// Record types. An IPv4 address.
pub const A: u16 = 1;
/// A name server.
pub const NS: u16 = 2;
/// The canonical name of an alias.
pub const CNAME: u16 = 5;
/// The start of a zone of authority.
pub const SOA: u16 = 6;
/// A pointer, to a name: what an address is looked up backwards for.
pub const PTR: u16 = 12;
/// A mail exchanger.
pub const MX: u16 = 15;
/// Text.
pub const TXT: u16 = 16;
/// An IPv6 address.
pub const AAAA: u16 = 28;
/// A service's server and port.
pub const SRV: u16 = 33;
/// EDNS(0)'s pseudo-record (RFC 6891).
pub const OPT: u16 = 41;
/// Every type, in a question.
pub const ANY: u16 = 255;
/// The Internet class.
pub const IN: u16 = 1;

/// The longest a cached answer is kept, as most resolvers cap it: a day.
pub const TTL_MAX: u32 = 86_400;
/// The longest an answer that a name or its data is not there is kept
/// (RFC 2308 suggests up to three hours).
pub const NEGATIVE_TTL_MAX: u32 = 3_600;

/// A message's header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    /// The query's number, which its answer repeats.
    pub id: u16,
    /// The flags, opcode and response code.
    pub flags: u16,
    /// How many questions, answers, authorities and additional records follow.
    pub questions: u16,
    /// How many answers.
    pub answers: u16,
    /// How many authority records.
    pub authorities: u16,
    /// How many additional records.
    pub additionals: u16,
}

impl Header {
    /// The response code.
    pub fn rcode(&self) -> u16 {
        self.flags & 0xf
    }
}

fn u16_at(message: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*message.get(at)?, *message.get(at + 1)?]))
}

fn u32_at(message: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(message.get(at..at + 4)?.try_into().ok()?))
}

/// The header of `message`.
pub fn header(message: &[u8]) -> Option<Header> {
    Some(Header {
        id: u16_at(message, 0)?,
        flags: u16_at(message, 2)?,
        questions: u16_at(message, 4)?,
        answers: u16_at(message, 6)?,
        authorities: u16_at(message, 8)?,
        additionals: u16_at(message, 10)?,
    })
}

/// Sets the message's number.
pub fn set_id(message: &mut [u8], id: u16) {
    if let Some(field) = message.get_mut(0..2) {
        field.copy_from_slice(&id.to_be_bytes());
    }
}

/// Reads the name at `at`: its labels, lower-cased and joined by dots
/// (the root is ""), and where what follows it starts. Pointers are
/// followed backwards only, so they cannot loop.
pub fn read_name(message: &[u8], at: usize) -> Option<(String, usize)> {
    let mut name = String::new();
    let mut pos = at;
    let mut end = None;
    let mut length = 0;
    loop {
        let len = *message.get(pos)?;
        match len >> 6 {
            0 if len == 0 => {
                return Some((name, end.unwrap_or(pos + 1)));
            }
            0 => {
                let label = message.get(pos + 1..pos + 1 + usize::from(len))?;
                length += label.len() + 1;
                if length > 255 {
                    return None;
                }
                if !name.is_empty() {
                    name.push('.');
                }
                for &byte in label {
                    match byte {
                        b'.' | b'\\' => {
                            name.push('\\');
                            name.push(char::from(byte));
                        }
                        0x21..=0x7e => name.push(char::from(byte.to_ascii_lowercase())),
                        _ => name.push_str(&format!("\\{byte:03}")),
                    }
                }
                pos += 1 + usize::from(len);
            }
            3 => {
                let target = usize::from(u16_at(message, pos)? & 0x3fff);
                if target >= pos {
                    return None;
                }
                end.get_or_insert(pos + 2);
                pos = target;
            }
            _ => return None,
        }
    }
}

/// Where the name at `at` ends.
fn skip_name(message: &[u8], at: usize) -> Option<usize> {
    let mut pos = at;
    loop {
        let len = *message.get(pos)?;
        match len >> 6 {
            0 if len == 0 => return Some(pos + 1),
            0 => pos += 1 + usize::from(len),
            3 => {
                message.get(pos + 1)?;
                return Some(pos + 2);
            }
            _ => return None,
        }
    }
}

/// A message's question.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    /// The name, lower-cased.
    pub name: String,
    /// The type asked for.
    pub qtype: u16,
    /// The class, IN.
    pub qclass: u16,
    /// Where the question ends.
    pub end: usize,
}

/// The one question of `message`.
pub fn question(message: &[u8]) -> Option<Question> {
    if header(message)?.questions != 1 {
        return None;
    }
    let (name, at) = read_name(message, HEADER)?;
    Some(Question {
        name,
        qtype: u16_at(message, at)?,
        qclass: u16_at(message, at + 2)?,
        end: at + 4,
    })
}

/// A record of a message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Record {
    /// 0 for the answers, 1 the authorities and 2 the additionals.
    pub section: u8,
    /// Its type.
    pub rtype: u16,
    /// Its class, or for OPT the UDP size.
    pub class: u16,
    /// How long, in seconds, it may be kept.
    pub ttl: u32,
    /// Where its owner's name starts.
    pub owner: usize,
    /// Where its time to live is.
    pub ttl_at: usize,
    /// Where its data starts and ends.
    pub data: (usize, usize),
}

/// Every record after the question, or `None` if the message does not
/// hold as many as its header says.
pub fn records(message: &[u8]) -> Option<Vec<Record>> {
    let header = header(message)?;
    let mut at = HEADER;
    for _ in 0..header.questions {
        at = skip_name(message, at)? + 4;
    }
    let mut records = Vec::new();
    for (section, count) in
        [header.answers, header.authorities, header.additionals].into_iter().enumerate()
    {
        for _ in 0..count {
            let owner = at;
            at = skip_name(message, at)?;
            let rtype = u16_at(message, at)?;
            let class = u16_at(message, at + 2)?;
            let ttl = u32_at(message, at + 4)?;
            let len = usize::from(u16_at(message, at + 8)?);
            let start = at + 10;
            message.get(start..start + len)?;
            records.push(Record {
                section: section as u8,
                rtype,
                class,
                ttl,
                owner,
                ttl_at: at + 4,
                data: (start, start + len),
            });
            at = start + len;
        }
    }
    Some(records)
}

/// How long the answer `message` may be kept, in seconds: the shortest
/// time to live of its records, or for one that says its name or data is
/// not there, its SOA's time to live or minimum, the shorter (RFC 2308);
/// `None` for one not to keep: a failure, a truncated one, or one with
/// nothing that says how long.
pub fn keep_for(message: &[u8]) -> Option<u32> {
    let header = header(message)?;
    if header.flags & TC != 0 || !matches!(header.rcode(), NOERROR | NXDOMAIN) {
        return None;
    }
    let records = records(message)?;
    let answers = records.iter().filter(|r| r.section == 0);
    if header.rcode() == NOERROR && header.answers > 0 {
        let others = records.iter().filter(|r| r.section > 0 && r.rtype != OPT);
        let ttl = answers.chain(others).map(|r| r.ttl).min()?;
        return Some(ttl.min(TTL_MAX));
    }
    // NXDOMAIN, or no data: the SOA among the authorities says how long.
    let soa = records.iter().find(|r| r.section == 1 && r.rtype == SOA)?;
    let (start, end) = soa.data;
    // The SOA's two names, then serial, refresh, retry, expire, minimum.
    let after = skip_name(message, skip_name(message, start)?)?;
    let minimum = u32_at(message, after + 16)?;
    if after + 20 != end {
        return None;
    }
    Some(soa.ttl.min(minimum).min(NEGATIVE_TTL_MAX))
}

/// Takes `seconds` from the time to live of each record of `message`
/// but its OPT, for an answer given out of the cache that long after it
/// came.
pub fn age(message: &mut [u8], seconds: u32) {
    let Some(records) = records(message) else { return };
    for record in records.iter().filter(|r| r.rtype != OPT) {
        let ttl = record.ttl.saturating_sub(seconds);
        message[record.ttl_at..record.ttl_at + 4].copy_from_slice(&ttl.to_be_bytes());
    }
}

/// Whether the query asks for DNSSEC records: its OPT's DO bit.
pub fn wants_dnssec(message: &[u8]) -> bool {
    records(message).is_some_and(|records| {
        records.iter().any(|r| r.section == 2 && r.rtype == OPT && r.ttl & 0x8000 != 0)
    })
}

/// The largest answer a client takes over UDP: its OPT's size, or 512
/// without one (RFC 6891).
pub fn udp_size(message: &[u8]) -> usize {
    records(message)
        .and_then(|records| {
            records.iter().find(|r| r.section == 2 && r.rtype == OPT).map(|r| usize::from(r.class))
        })
        .map_or(512, |size| size.max(512))
}

/// Lowers the UDP size `message`'s OPT record offers to `max`, if it
/// offers more: a forwarder asks no more of the servers it forwards to
/// than what arrives unfragmented.
pub fn limit_udp_size(message: &mut [u8], max: u16) {
    let Some(records) = records(message) else { return };
    if let Some(opt) = records.iter().find(|r| r.section == 2 && r.rtype == OPT && r.class > max) {
        message[opt.ttl_at - 2..opt.ttl_at].copy_from_slice(&max.to_be_bytes());
    }
}

/// The start of an answer to `query`: its header, as a response with
/// `rcode` and recursion available, and its question.
fn answer_start(query: &[u8], question: &Question, rcode: u16) -> Vec<u8> {
    let header = header(query).unwrap_or(Header {
        id: 0,
        flags: 0,
        questions: 0,
        answers: 0,
        authorities: 0,
        additionals: 0,
    });
    let flags = QR | (header.flags & (RD | CD | 0x7800)) | RA | rcode;
    let mut out = Vec::with_capacity(question.end + 32);
    out.extend_from_slice(&header.id.to_be_bytes());
    out.extend_from_slice(&flags.to_be_bytes());
    out.extend_from_slice(&[0, 1, 0, 0, 0, 0, 0, 0]);
    out.extend_from_slice(&query[HEADER..question.end]);
    out
}

/// A failure for `query`: SERVFAIL, REFUSED or the like, with its
/// question.
pub fn failure(query: &[u8], question: &Question, rcode: u16) -> Vec<u8> {
    answer_start(query, question, rcode)
}

/// The answer to a query that does not hold one question: FORMERR with
/// the header alone, numbered as the query was. `None` for bytes too
/// short to hold a header.
pub fn format_error(query: &[u8]) -> Option<Vec<u8>> {
    let mut out = query.get(..HEADER)?.to_vec();
    out[2..4].copy_from_slice(&(QR | RA | FORMERR).to_be_bytes());
    out[4..12].fill(0);
    Some(out)
}

/// `answer`, cut to its header and question with the TC bit set if it is
/// longer than `max`, as a UDP client is told to ask again over TCP.
pub fn fit(answer: Vec<u8>, max: usize) -> Vec<u8> {
    if answer.len() <= max {
        return answer;
    }
    let Some(question) = question(&answer) else { return answer };
    let mut cut = answer[..question.end].to_vec();
    let flags = u16_at(&cut, 2).unwrap_or(0) | TC;
    cut[2..4].copy_from_slice(&flags.to_be_bytes());
    cut[6..12].fill(0);
    cut
}

/// An answer the resolver gives itself, without asking a server: for
/// `localhost` and the names below it, and their addresses' reverse
/// names (RFC 6761), and NXDOMAIN for `invalid` and below, and for the
/// `.local` names that mDNS answers on the link (RFC 6762), never a DNS
/// server.
pub fn local_answer(query: &[u8], question: &Question) -> Option<Vec<u8>> {
    let name = question.name.as_str();
    let below = |zone: &str| name == zone || name.ends_with(&format!(".{zone}"));
    if below("invalid") || below("local") {
        return Some(answer_start(query, question, NXDOMAIN));
    }
    let localhost = below("localhost");
    let reverse = name == "1.0.0.127.in-addr.arpa"
        || name == "1.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.ip6.arpa";
    if !localhost && !reverse {
        return None;
    }
    let mut out = answer_start(query, question, NOERROR);
    let mut record = |rtype: u16, data: &[u8]| {
        // A pointer to the question's name.
        out.extend_from_slice(&[0xc0, HEADER as u8]);
        out.extend_from_slice(&rtype.to_be_bytes());
        out.extend_from_slice(&IN.to_be_bytes());
        out.extend_from_slice(&0u32.to_be_bytes());
        out.extend_from_slice(&(data.len() as u16).to_be_bytes());
        out.extend_from_slice(data);
    };
    let any = question.qtype == ANY;
    let mut count = 0u16;
    if question.qclass == IN || question.qclass == ANY {
        if localhost && (question.qtype == A || any) {
            record(A, &Ipv4Addr::LOCALHOST.octets());
            count += 1;
        }
        if localhost && (question.qtype == AAAA || any) {
            record(AAAA, &Ipv6Addr::LOCALHOST.octets());
            count += 1;
        }
        if reverse && (question.qtype == PTR || any) {
            record(PTR, b"\x09localhost\x00");
            count += 1;
        }
    }
    out[6..8].copy_from_slice(&count.to_be_bytes());
    Some(out)
}

/// Whether `name` is `local` or below it: a name multicast DNS answers
/// on the link (RFC 6762), never a DNS server.
pub fn is_multicast_name(name: &str) -> bool {
    let name = name.strip_suffix('.').unwrap_or(name);
    // Not by slicing: a name's last bytes may be inside a character.
    name.eq_ignore_ascii_case("local")
        || name
            .get(name.len().saturating_sub(6)..)
            .is_some_and(|end| name.len() > 6 && end.eq_ignore_ascii_case(".local"))
}

/// The answer to `query`, asking `question`, from `addresses`, the
/// question's name's: an A record for each IPv4 one and an AAAA record for
/// each IPv6 one, as its type asks, each kept `ttl` seconds. NXDOMAIN if
/// there are none, and none of the type asked for is no error with no
/// records, as RFC 2308 has it.
pub fn address_answer(
    query: &[u8],
    question: &Question,
    addresses: &[IpAddr],
    ttl: u32,
) -> Vec<u8> {
    let rcode = if addresses.is_empty() { NXDOMAIN } else { NOERROR };
    let mut out = answer_start(query, question, rcode);
    let any = question.qtype == ANY;
    let mut count = 0u16;
    if question.qclass == IN || question.qclass == ANY {
        for address in addresses {
            let (rtype, data) = match address {
                IpAddr::V4(v4) => (A, v4.octets().to_vec()),
                IpAddr::V6(v6) => (AAAA, v6.octets().to_vec()),
            };
            if (question.qtype != rtype && !any) || count == u16::MAX {
                continue;
            }
            // A pointer to the question's name.
            out.extend_from_slice(&[0xc0, HEADER as u8]);
            out.extend_from_slice(&rtype.to_be_bytes());
            out.extend_from_slice(&IN.to_be_bytes());
            out.extend_from_slice(&ttl.to_be_bytes());
            out.extend_from_slice(&(data.len() as u16).to_be_bytes());
            out.extend_from_slice(&data);
            count += 1;
        }
    }
    out[6..8].copy_from_slice(&count.to_be_bytes());
    out
}

/// The address a reverse name is for: `4.3.2.1.in-addr.arpa` is 1.2.3.4,
/// and a name of 32 nibbles below `ip6.arpa` is an IPv6 address (RFC 1035
/// 3.5, RFC 3596 2.5). `None` for any other name.
pub fn reverse_address(name: &str) -> Option<IpAddr> {
    let name = name.strip_suffix('.').unwrap_or(name).to_ascii_lowercase();
    if let Some(labels) = name.strip_suffix(".in-addr.arpa") {
        let mut octets = [0u8; 4];
        let mut parts = labels.split('.').rev();
        for octet in &mut octets {
            let part = parts.next()?;
            // Digits alone, as an address writes them: no sign, no leading zero.
            if part.is_empty() || part.len() > 3 || !part.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            if part.len() > 1 && part.starts_with('0') {
                return None;
            }
            *octet = part.parse().ok()?;
        }
        return parts.next().is_none().then_some(IpAddr::V4(Ipv4Addr::from(octets)));
    }
    let labels = name.strip_suffix(".ip6.arpa")?;
    let mut value = 0u128;
    let mut count = 0;
    for label in labels.split('.').rev() {
        let [digit] = label.as_bytes() else { return None };
        value = value << 4 | u128::from(char::from(*digit).to_digit(16)?);
        count += 1;
    }
    (count == 32).then_some(IpAddr::V6(Ipv6Addr::from(value)))
}

/// The answer to `query`, a PTR question: a PTR record for each of
/// `names`, each kept `ttl` seconds. NXDOMAIN if there are none. A name
/// with an empty label or one over 63 bytes is left out.
pub fn name_answer(query: &[u8], question: &Question, names: &[String], ttl: u32) -> Vec<u8> {
    let mut data = Vec::new();
    for name in names {
        let mut encoded = Vec::with_capacity(name.len() + 2);
        let trimmed = name.strip_suffix('.').unwrap_or(name);
        let labels = trimmed.split('.').map(|label| {
            u8::try_from(label.len())
                .ok()
                .filter(|&len| (1..64).contains(&len))
                .map(|len| (len, label))
        });
        let mut whole = !trimmed.is_empty();
        for label in labels {
            let Some((len, label)) = label else {
                whole = false;
                break;
            };
            encoded.push(len);
            encoded.extend_from_slice(label.as_bytes());
        }
        if whole {
            encoded.push(0);
            data.push(encoded);
        }
    }
    let rcode = if data.is_empty() { NXDOMAIN } else { NOERROR };
    let mut out = answer_start(query, question, rcode);
    let asked = question.qtype == PTR || question.qtype == ANY;
    let mut count = 0u16;
    if asked && (question.qclass == IN || question.qclass == ANY) {
        for encoded in data.iter().take(usize::from(u16::MAX)) {
            // A pointer to the question's name.
            out.extend_from_slice(&[0xc0, HEADER as u8]);
            out.extend_from_slice(&PTR.to_be_bytes());
            out.extend_from_slice(&IN.to_be_bytes());
            out.extend_from_slice(&ttl.to_be_bytes());
            out.extend_from_slice(&(encoded.len() as u16).to_be_bytes());
            out.extend_from_slice(encoded);
            count += 1;
        }
    }
    out[6..8].copy_from_slice(&count.to_be_bytes());
    out
}

/// A query for `name` of type `qtype`, numbered `id`, asking for
/// recursion, with an OPT record offering `udp` bytes (RFC 6891).
pub fn query(name: &str, qtype: u16, id: u16, udp: u16) -> Option<Vec<u8>> {
    query_with(name, qtype, IN, id, RD, Some(Edns { udp, dnssec: false }))
}

/// What a query's OPT record says (RFC 6891): the UDP size it offers,
/// and whether it wants DNSSEC's records (the DO bit, RFC 3225).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Edns {
    /// The bytes of the largest answer over UDP it takes.
    pub udp: u16,
    /// Whether it asks for signatures with the records.
    pub dnssec: bool,
}

/// The DO bit of an OPT record's extended flags.
pub const DO: u16 = 1 << 15;

/// A query for `name` of type `qtype` in class `qclass`, numbered `id`,
/// with the header's `flags` (RD, AD and CD among them), and an OPT
/// record if `edns` is given; `None` for a name that is not one.
pub fn query_with(
    name: &str,
    qtype: u16,
    qclass: u16,
    id: u16,
    flags: u16,
    edns: Option<Edns>,
) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(name.len() + 32);
    out.extend_from_slice(&id.to_be_bytes());
    out.extend_from_slice(&flags.to_be_bytes());
    out.extend_from_slice(&[0, 1, 0, 0, 0, 0, 0, u8::from(edns.is_some())]);
    let trimmed = name.strip_suffix('.').unwrap_or(name);
    if !trimmed.is_empty() {
        for label in trimmed.split('.') {
            let len = u8::try_from(label.len()).ok().filter(|&len| (1..64).contains(&len))?;
            out.push(len);
            out.extend_from_slice(label.as_bytes());
        }
    }
    out.push(0);
    if out.len() - HEADER > 255 {
        return None;
    }
    out.extend_from_slice(&qtype.to_be_bytes());
    out.extend_from_slice(&qclass.to_be_bytes());
    if let Some(edns) = edns {
        // The OPT record: the root's name, its type, the size, the
        // extended response code and version 0, the flags, no options.
        out.push(0);
        out.extend_from_slice(&OPT.to_be_bytes());
        out.extend_from_slice(&edns.udp.to_be_bytes());
        out.extend_from_slice(&[0, 0]);
        out.extend_from_slice(&(if edns.dnssec { DO } else { 0 }).to_be_bytes());
        out.extend_from_slice(&[0, 0]);
    }
    Some(out)
}

/// Whether `answer` answers the question `asked`: the same name, type and
/// class, as the response it says it is.
pub fn answers(answer: &[u8], asked: &Question) -> bool {
    let Some(header) = header(answer) else { return false };
    header.flags & QR != 0
        && question(answer).is_some_and(|got| {
            got.name == asked.name && got.qtype == asked.qtype && got.qclass == asked.qclass
        })
}

/// A record's type as dig(1) names it.
pub fn type_name(rtype: u16) -> String {
    match rtype {
        A => "A".into(),
        NS => "NS".into(),
        CNAME => "CNAME".into(),
        SOA => "SOA".into(),
        PTR => "PTR".into(),
        MX => "MX".into(),
        TXT => "TXT".into(),
        AAAA => "AAAA".into(),
        SRV => "SRV".into(),
        OPT => "OPT".into(),
        ANY => "ANY".into(),
        other => format!("TYPE{other}"),
    }
}

/// The type dig(1) calls `name`.
pub fn type_by_name(name: &str) -> Option<u16> {
    let upper = name.to_ascii_uppercase();
    [A, NS, CNAME, SOA, PTR, MX, TXT, AAAA, SRV, ANY]
        .into_iter()
        .find(|&t| type_name(t) == upper)
        .or_else(|| upper.strip_prefix("TYPE").and_then(|n| n.parse().ok()))
}

/// The data of `record` of `message` as text, as dig(1) shows it, for the
/// types resolvectl shows; others as their length.
pub fn data_text(message: &[u8], record: &Record) -> String {
    let (start, end) = record.data;
    let data = &message[start..end];
    let name =
        |at| read_name(message, at).map_or_else(|| "?".into(), |(name, _)| format!("{name}."));
    match record.rtype {
        A if data.len() == 4 => Ipv4Addr::new(data[0], data[1], data[2], data[3]).to_string(),
        AAAA if data.len() == 16 => {
            Ipv6Addr::from(<[u8; 16]>::try_from(data).unwrap_or([0; 16])).to_string()
        }
        CNAME | NS | PTR => name(start),
        MX if data.len() > 2 => {
            format!("{} {}", u16_at(message, start).unwrap_or(0), name(start + 2))
        }
        TXT => {
            let mut parts = Vec::new();
            let mut at = 0;
            while let Some(&len) = data.get(at) {
                let text = data.get(at + 1..at + 1 + usize::from(len)).unwrap_or_default();
                parts.push(format!("\"{}\"", String::from_utf8_lossy(text)));
                at += 1 + usize::from(len);
            }
            parts.join(" ")
        }
        _ => format!("\\# {}", data.len()),
    }
}

/// The addresses of the type `kind` that the DNS server at `server` has for
/// `host`, asked under the number `id` and waited for up to `wait`; none if
/// it answers nothing. For programs that cannot ask through the system's
/// resolver.
pub fn ask(
    server: IpAddr,
    port: u16,
    host: &str,
    kind: u16,
    id: u16,
    wait: Duration,
) -> Option<Vec<IpAddr>> {
    let until = Instant::now() + wait;
    let from: IpAddr = match server {
        IpAddr::V4(_) => Ipv4Addr::UNSPECIFIED.into(),
        IpAddr::V6(_) => std::net::Ipv6Addr::UNSPECIFIED.into(),
    };
    // A socket of its own for each, on a port that nobody can guess.
    let socket = UdpSocket::bind((from, 0)).ok()?;
    socket.connect((server, port)).ok()?;
    let query = query(host, kind, id, 1232)?;
    let asked = question(&query)?;
    socket.send(&query).ok()?;
    let mut answer = [0; 1232];
    loop {
        let left = until.checked_duration_since(Instant::now()).filter(|left| !left.is_zero())?;
        socket.set_read_timeout(Some(left)).ok()?;
        let length = socket.recv(&mut answer).ok()?;
        let answer = &answer[..length];
        if header(answer).is_some_and(|header| header.id == id) && answers(answer, &asked) {
            return Some(listed(answer, kind));
        }
    }
}

/// The addresses of the type `kind` in `answer`, whoever's they are: a
/// server that looks a name up follows its other names itself.
fn listed(answer: &[u8], kind: u16) -> Vec<IpAddr> {
    let records = records(answer).unwrap_or_default().into_iter();
    records
        .filter(|record| record.section == 0 && record.rtype == kind)
        .filter_map(|record| {
            let data = answer.get(record.data.0..record.data.1)?;
            match kind {
                A => <[u8; 4]>::try_from(data).ok().map(IpAddr::from),
                _ => <[u8; 16]>::try_from(data).ok().map(IpAddr::from),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An answer for www.example.com A: a CNAME to example.com (TTL 300)
    /// and its address (TTL 60), with names compressed.
    fn answer() -> Vec<u8> {
        let mut m = vec![0x12, 0x34, 0x81, 0x80, 0, 1, 0, 2, 0, 0, 0, 0];
        m.extend_from_slice(b"\x03WWW\x07example\x03com\x00\x00\x01\x00\x01");
        // www.example.com CNAME example.com
        m.extend_from_slice(&[0xc0, 12, 0, 5, 0, 1, 0, 0, 1, 44, 0, 2, 0xc0, 16]);
        // example.com A 93.184.216.34
        m.extend_from_slice(&[0xc0, 16, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 93, 184, 216, 34]);
        m
    }

    #[test]
    fn questions_and_records_read() {
        let m = answer();
        let q = question(&m).unwrap();
        assert_eq!((q.name.as_str(), q.qtype, q.qclass, q.end), ("www.example.com", A, IN, 33));
        let records = records(&m).unwrap();
        assert_eq!(records.len(), 2);
        assert_eq!((records[0].rtype, records[0].ttl), (CNAME, 300));
        assert_eq!(data_text(&m, &records[0]), "example.com.");
        assert_eq!(data_text(&m, &records[1]), "93.184.216.34");
        assert_eq!(keep_for(&m), Some(60));
    }

    #[test]
    fn answers_age_and_fit() {
        let mut m = answer();
        age(&mut m, 50);
        let records = records(&m).unwrap();
        assert_eq!((records[0].ttl, records[1].ttl), (250, 10));
        age(&mut m, 50);
        assert_eq!(records_ttls(&m), [200, 0]);
        let cut = fit(m.clone(), 40);
        assert_eq!(cut.len(), 33);
        let header = header(&cut).unwrap();
        assert!(header.flags & TC != 0);
        assert_eq!((header.questions, header.answers), (1, 0));
        assert_eq!(fit(m.clone(), 512), m);
    }

    fn records_ttls(m: &[u8]) -> Vec<u32> {
        records(m).unwrap().iter().map(|r| r.ttl).collect()
    }

    #[test]
    fn a_name_that_is_not_there_is_kept_as_its_soa_says() {
        let mut m = vec![0, 7, 0x81, 0x83, 0, 1, 0, 0, 0, 1, 0, 0];
        m.extend_from_slice(b"\x04nope\x07example\x00\x00\x01\x00\x01");
        // example SOA ns. host. 1 2 3 4 300, TTL 900
        m.extend_from_slice(&[0xc0, 17, 0, 6, 0, 1, 0, 0, 3, 132, 0, 30]);
        m.extend_from_slice(b"\x02ns\x00\x04host\x00");
        for value in [1u32, 2, 3, 4, 300] {
            m.extend_from_slice(&value.to_be_bytes());
        }
        assert_eq!(keep_for(&m), Some(300));
        // A failure is not kept.
        m[3] = 0x82;
        assert_eq!(keep_for(&m), None);
    }

    #[test]
    fn looping_and_short_messages_are_refused() {
        let mut m = vec![0, 1, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0];
        // A pointer to itself.
        m.extend_from_slice(&[0xc0, 12, 0, 1, 0, 1]);
        assert_eq!(question(&m), None);
        assert_eq!(question(&m[..5]), None);
        let mut a = answer();
        a.truncate(a.len() - 2);
        assert_eq!(records(&a), None);
        assert_eq!(keep_for(&a), None);
    }

    #[test]
    fn queries_are_made_and_answered_locally() {
        let q = query("LocalHost.", A, 9, 1232).unwrap();
        let asked = question(&q).unwrap();
        assert_eq!(asked.name, "localhost");
        assert_eq!(udp_size(&q), 1232);
        let mut big = query("example.com", A, 1, 4096).unwrap();
        limit_udp_size(&mut big, 1232);
        assert_eq!(udp_size(&big), 1232);
        limit_udp_size(&mut big, 4096);
        assert_eq!(udp_size(&big), 1232);
        assert!(!wants_dnssec(&q));
        let a = local_answer(&q, &asked).unwrap();
        assert!(answers(&a, &asked));
        let records = records(&a).unwrap();
        assert_eq!(data_text(&a, &records[0]), "127.0.0.1");
        assert_eq!(header(&a).unwrap().id, 9);
        let q = query("printer.local", AAAA, 1, 512).unwrap();
        let a = local_answer(&q, &question(&q).unwrap()).unwrap();
        assert_eq!(header(&a).unwrap().rcode(), NXDOMAIN);
        let q = query("example.com", A, 1, 512).unwrap();
        assert_eq!(local_answer(&q, &question(&q).unwrap()), None);
        assert_eq!(query(&"a".repeat(64), A, 1, 512), None);
        assert_eq!(type_by_name("aaaa"), Some(AAAA));
        assert_eq!(type_by_name("TYPE65"), Some(65));
    }

    #[test]
    fn a_query_with_no_single_question_is_a_format_error() {
        let mut two = query("web", A, 9, 512).unwrap();
        two[5] = 2;
        let out = format_error(&two).unwrap();
        assert_eq!(out.len(), HEADER);
        let header = header(&out).unwrap();
        assert_eq!((header.id, header.flags, header.rcode()), (9, QR | RA | FORMERR, FORMERR));
        assert_eq!((header.questions, header.answers, header.authorities), (0, 0, 0));
        assert_eq!(format_error(&two[..5]), None);
    }

    #[test]
    fn a_reverse_name_is_the_address_it_spells_backwards() {
        assert_eq!(reverse_address("2.0.89.10.in-addr.arpa"), Some("10.89.0.2".parse().unwrap()));
        assert_eq!(reverse_address("2.0.89.10.IN-ADDR.ARPA."), Some("10.89.0.2".parse().unwrap()));
        let v6 = "1.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.9.8.0.0.0.0.d.f.ip6.arpa";
        assert_eq!(reverse_address(v6), Some("fd00:89::1".parse().unwrap()));
        for not in [
            "10.89.0.in-addr.arpa",
            "1.2.0.89.10.in-addr.arpa",
            "256.0.89.10.in-addr.arpa",
            "02.0.89.10.in-addr.arpa",
            "+2.0.89.10.in-addr.arpa",
            "a.0.89.10.in-addr.arpa",
            "web.dns.podman",
            "1.0.0.ip6.arpa",
            "g.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.9.8.0.0.0.0.d.f.ip6.arpa",
            "10.1.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.9.8.0.0.0.0.d.f.ip6.arpa",
        ] {
            assert_eq!(reverse_address(not), None, "{not}");
        }
    }

    #[test]
    fn a_pointer_question_is_answered_with_the_names_given() {
        let q = query("2.0.89.10.in-addr.arpa", PTR, 11, 512).unwrap();
        let asked = question(&q).unwrap();
        let names = vec!["web.dns.podman".to_string(), "db".to_string()];
        let a = name_answer(&q, &asked, &names, 60);
        assert!(answers(&a, &asked));
        let got = records(&a).unwrap();
        assert_eq!(got.len(), 2);
        assert_eq!((got[0].rtype, got[0].ttl), (PTR, 60));
        assert_eq!(read_name(&a, got[0].data.0).unwrap().0, "web.dns.podman");
        assert_eq!(read_name(&a, got[1].data.0).unwrap().0, "db");
        assert_eq!(header(&a).unwrap().id, 11);
        let none = name_answer(&q, &asked, &[], 60);
        assert_eq!(header(&none).unwrap().rcode(), NXDOMAIN);
        let broken = name_answer(&q, &asked, &["a..b".to_string(), "x".repeat(64)], 60);
        assert_eq!(header(&broken).unwrap().rcode(), NXDOMAIN);
        // A name that is there with no record of the type asked: no error, no records.
        let q = query("2.0.89.10.in-addr.arpa", A, 11, 512).unwrap();
        let none_of_type = name_answer(&q, &question(&q).unwrap(), &names, 60);
        assert_eq!(
            (header(&none_of_type).unwrap().rcode(), header(&none_of_type).unwrap().answers),
            (NOERROR, 0)
        );
    }

    #[test]
    fn local_names_are_answered_with_the_addresses_mdns_found() {
        assert!(is_multicast_name("printer.local") && is_multicast_name("B.LOCAL."));
        assert!(is_multicast_name("local") && !is_multicast_name("notlocal"));
        assert!(!is_multicast_name("local.example") && !is_multicast_name("xlocal"));
        assert!(!is_multicast_name("a\u{e9}12345") && !is_multicast_name("\u{e9}local"));
        let found: [IpAddr; 2] = [Ipv4Addr::new(10, 0, 0, 2).into(), Ipv6Addr::LOCALHOST.into()];
        let q = query("b.local", A, 4, 512).unwrap();
        let asked = question(&q).unwrap();
        let a = address_answer(&q, &asked, &found, 120);
        assert!(answers(&a, &asked));
        let got = records(&a).unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!((data_text(&a, &got[0]), got[0].ttl), ("10.0.0.2".into(), 120));
        // Found, but with no address of the type: no records, no error.
        let a = address_answer(&q, &asked, &found[1..], 120);
        assert_eq!((header(&a).unwrap().rcode(), header(&a).unwrap().answers), (NOERROR, 0));
        let a = address_answer(&q, &asked, &[], 120);
        assert_eq!(header(&a).unwrap().rcode(), NXDOMAIN);
    }
}
