// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where a packet's headers are.

use crate::sum;

/// The bytes of the shortest IPv4 header, and of an IPv6 one.
const IPV4: usize = 20;
const IPV6: usize = 40;
/// The bytes of the shortest TCP header, and of a UDP one.
const TCP: usize = 20;
const UDP: usize = 8;
/// The longest IP packet, with its header.
pub const IP_MOST: usize = 65_535;

/// The protocols whose checksums cover their payload with a part of the IP
/// header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transport {
    /// TCP.
    Tcp,
    /// UDP.
    Udp,
}

impl Transport {
    /// Its number in an IP header.
    pub fn number(self) -> u8 {
        match self {
            Transport::Tcp => 6,
            Transport::Udp => 17,
        }
    }

    /// Where its header has its checksum.
    pub fn sum_at(self) -> usize {
        match self {
            Transport::Tcp => 16,
            Transport::Udp => 6,
        }
    }
}

/// Where the headers of a TCP or UDP packet are, from its first byte, that
/// of its Ethernet header if it has one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Headers {
    /// Its IP header.
    pub ip: u16,
    /// Its TCP or UDP header.
    pub transport: u16,
    /// What that header is for.
    pub payload: u16,
    /// Whether it is IPv6's.
    pub v6: bool,
    /// What its transport header is.
    pub protocol: Transport,
}

impl Headers {
    /// Finds the headers of `packet`, whose IP header is at `ip`: them, and
    /// where the packet ends, after which a short frame is padded. `None`
    /// for a packet that is not TCP or UDP, is a fragment, or is shorter
    /// than it says.
    pub fn find(packet: &[u8], ip: usize) -> Option<(Headers, usize)> {
        let header = packet.get(ip..)?;
        let version = header.first()? >> 4;
        let (transport, end, number) = match version {
            4 => ipv4(header)?,
            6 => ipv6(header)?,
            _ => return None,
        };
        let segment = header.get(transport..end)?;
        let (protocol, len) = match number {
            6 => (Transport::Tcp, usize::from(*segment.get(12)? >> 4) * 4),
            17 => (Transport::Udp, UDP),
            _ => return None,
        };
        if protocol == Transport::Tcp && len < TCP || segment.len() < len {
            return None;
        }
        let headers = Headers {
            ip: u16::try_from(ip).ok()?,
            transport: u16::try_from(ip + transport).ok()?,
            payload: u16::try_from(ip + transport + len).ok()?,
            v6: version == 6,
            protocol,
        };
        Some((headers, ip + end))
    }

    /// Where the packet has its TCP or UDP checksum.
    pub fn sum_at(&self) -> usize {
        usize::from(self.transport) + self.protocol.sum_at()
    }

    /// The sum of the pseudo-header: the addresses, the protocol and
    /// `len`, the bytes from the TCP or UDP header on (RFC 9293, section
    /// 3.1; RFC 8200, section 8.1).
    ///
    /// # Panics
    ///
    /// If `packet` is shorter than its headers.
    pub fn pseudo(&self, packet: &[u8], len: usize) -> u16 {
        let ip = usize::from(self.ip);
        let addresses = if self.v6 { ip + 8..ip + 40 } else { ip + 12..ip + 20 };
        // At most IP_MOST, so that its high half is zero.
        let rest = sum::join(u16::from(self.protocol.number()), len as u16);
        sum::join(sum::of(&packet[addresses]), rest)
    }
}

/// An IPv4 header's end, its packet's, and its protocol.
fn ipv4(header: &[u8]) -> Option<(usize, usize, u8)> {
    let fixed: &[u8; IPV4] = header.first_chunk()?;
    let len = usize::from(fixed[0] & 0xf) * 4;
    let end = usize::from(u16::from_be_bytes([fixed[2], fixed[3]]));
    let good = len >= IPV4 && len <= end && end <= header.len() && !is_fragment(header);
    good.then_some((len, end, fixed[9]))
}

/// Whether an IPv4 header is a fragment's: more follow, or it is not the
/// first.
fn is_fragment(header: &[u8]) -> bool {
    let Some(fixed) = header.first_chunk::<IPV4>() else { return false };
    fixed[0] >> 4 == 4 && u16::from_be_bytes([fixed[6], fixed[7]]) & 0x3fff != 0
}

/// The end of an IPv6 header and the extension headers after it, its
/// packet's end, and the protocol of what follows them.
fn ipv6(header: &[u8]) -> Option<(usize, usize, u8)> {
    let fixed: &[u8; IPV6] = header.first_chunk()?;
    let end = IPV6 + usize::from(u16::from_be_bytes([fixed[4], fixed[5]]));
    let packet = header.get(..end)?;
    let (mut next, mut at) = (fixed[6], IPV6);
    // Hop-by-hop options, routing and destination options: each has the
    // next one's number, and its own length in units of 8 bytes, the first
    // not counted (RFC 8200, section 4).
    while matches!(next, 0 | 43 | 60) {
        let [after, units] = *packet.get(at..)?.first_chunk()?;
        next = after;
        at += (usize::from(units) + 1) * 8;
    }
    (at <= end).then_some((at, end, next))
}

/// Whether the TCP or UDP checksum of `packet`, whose IP header is at `ip`,
/// is right. A packet that has none is sound: one that is neither, or a UDP
/// datagram over IPv4 sent without one. A fragment over IPv4 is not, for
/// the sum in it is the whole datagram's, and neither is a UDP datagram cut
/// short. The rest of what may be wrong with a packet is for the stack to
/// find.
pub fn is_sound(packet: &[u8], ip: usize) -> bool {
    let Some((headers, end)) = Headers::find(packet, ip) else {
        return !packet.get(ip..).is_some_and(is_fragment);
    };
    let transport = usize::from(headers.transport);
    let mut segment = &packet[transport..end];
    if headers.protocol == Transport::Udp {
        let at = headers.sum_at();
        if packet[at..at + 2] == [0, 0] {
            return !headers.v6;
        }
        // UDP has a length of its own, and what is in the packet past it is
        // no part of the datagram.
        let len = u16::from_be_bytes([packet[transport + 4], packet[transport + 5]]);
        let Some(datagram) = segment.get(..usize::from(len)) else { return false };
        segment = datagram;
    }
    sum::join(headers.pseudo(packet, segment.len()), sum::of(segment)) == 0xffff
}
