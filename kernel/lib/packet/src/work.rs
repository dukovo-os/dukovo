// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is still to be done to a packet before it is on the wire.

use crate::headers::{Headers, Transport};
use crate::sum;

/// The most bytes of headers a packet with [`Work`] has: Ethernet's with a
/// VLAN tag, and IP's and TCP's, each with all the options it can have.
pub const HEADERS_MOST: usize = 14 + 4 + 60 + 60;

/// TCP's flags, in the byte of the header at 13.
const FIN: u8 = 0x01;
const PSH: u8 = 0x08;
const CWR: u8 = 0x80;

/// What a packet still needs: its TCP or UDP checksum, whose field holds
/// nothing yet, and to be cut into frames if it is longer than one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Work {
    /// Where its headers are.
    pub headers: Headers,
    /// The most bytes of TCP payload in a frame, for a packet to cut; 0 for
    /// one that is a frame already.
    pub cut: u16,
}

/// A packet's headers on their own, for a card's driver to change and hand
/// to the card before the payload.
pub struct Head {
    bytes: [u8; HEADERS_MOST],
    len: usize,
}

impl core::ops::Deref for Head {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

impl core::ops::DerefMut for Head {
    fn deref_mut(&mut self) -> &mut [u8] {
        &mut self.bytes[..self.len]
    }
}

impl Work {
    /// The work of a packet of the machine's own, whole in `packet` with its
    /// IP header at `ip`, to be cut into frames of `cut` bytes of payload,
    /// or 0. `None` for one that needs none: neither TCP nor UDP, or with
    /// more headers than a card looks through ([`HEADERS_MOST`]).
    pub fn of(packet: &[u8], ip: usize, cut: u16) -> Option<Work> {
        let (headers, _) = Headers::find(packet, ip)?;
        let known = usize::from(headers.payload) <= HEADERS_MOST;
        known.then_some(Work { headers, cut })
    }

    /// The same work for the packet with `by` more bytes before its IP
    /// header, or fewer: a VLAN's tag, put on or taken off.
    pub fn moved(self, by: i16) -> Option<Work> {
        let Headers { ip, transport, payload, v6, protocol } = self.headers;
        let moved = |at: u16| at.checked_add_signed(by);
        let headers = Headers {
            ip: moved(ip)?,
            transport: moved(transport)?,
            payload: moved(payload)?,
            v6,
            protocol,
        };
        (usize::from(headers.payload) <= HEADERS_MOST).then_some(Work { headers, ..self })
    }

    /// How many frames `packet` becomes.
    pub fn frames(&self, packet: &[u8]) -> usize {
        let payload = packet.len().saturating_sub(usize::from(self.headers.payload));
        match usize::from(self.cut) {
            0 => 1,
            cut => payload.div_ceil(cut).max(1),
        }
    }

    /// The headers of `packet`.
    pub fn head(&self, packet: &[u8]) -> Head {
        let len = usize::from(self.headers.payload).min(packet.len()).min(HEADERS_MOST);
        let mut bytes = [0; HEADERS_MOST];
        bytes[..len].copy_from_slice(&packet[..len]);
        Head { bytes, len }
    }

    /// Writes the checksum of `packet`, which is not to be cut, or is to be
    /// looked at as it is.
    pub fn finish(&self, packet: &mut [u8]) {
        let (from, at) = (usize::from(self.headers.transport), self.headers.sum_at());
        if packet.len() < usize::from(self.headers.payload) {
            return;
        }
        packet[at..at + 2].fill(0);
        let pseudo = self.headers.pseudo(packet, packet.len() - from);
        let sum = field(self.headers.protocol, sum::join(pseudo, sum::of(&packet[from..])));
        packet[at..at + 2].copy_from_slice(&sum);
    }
}

/// A sum as its header holds it: its complement, and for UDP never zero,
/// which says that there is none.
fn field(protocol: Transport, sum: u16) -> [u8; 2] {
    let field = if protocol == Transport::Udp && sum == 0xffff { 0xffff } else { !sum };
    field.to_be_bytes()
}

/// Cuts a packet into frames, for a card that cannot: each has the packet's
/// headers, with the length, the sequence number and the checksums its own.
/// It keeps its place and not the packet, so that a sender without room for
/// every frame goes on later.
pub struct Cutter {
    work: Work,
    head: Head,
    /// Where the next frame's payload starts, and its number.
    at: usize,
    number: u16,
    /// The parts of the sums that every frame has: the IPv4 header's
    /// without its length and number, and the TCP header's with the
    /// pseudo-header's, without its length, sequence number and flags.
    ip_sum: u16,
    tcp_sum: u16,
    sequence: u32,
    flags: u8,
    id: u16,
}

impl Cutter {
    /// Cuts `packet`, whose work this is. `None` for one that is not TCP's
    /// or not to be cut, or that is shorter than its headers.
    pub fn new(packet: &[u8], work: Work) -> Option<Cutter> {
        let headers = work.headers;
        let whole = packet.len() >= usize::from(headers.payload);
        if !whole || work.cut == 0 || headers.protocol != Transport::Tcp {
            return None;
        }
        let (ip, tcp) = (usize::from(headers.ip), usize::from(headers.transport));
        let mut head = work.head(packet);
        let sequence = u32::from_be_bytes(*head[tcp + 4..].first_chunk()?);
        let flags = head[tcp + 13];
        let mut id = 0;
        if !headers.v6 {
            id = u16::from_be_bytes(*head[ip + 4..].first_chunk()?);
            head[ip + 2..ip + 6].fill(0);
            head[ip + 10..ip + 12].fill(0);
        }
        head[tcp + 4..tcp + 8].fill(0);
        head[tcp + 13] = 0;
        head[tcp + 16..tcp + 18].fill(0);
        let ip_sum = if headers.v6 { 0 } else { sum::of(&head[ip..tcp]) };
        let tcp_sum = sum::join(headers.pseudo(&head, 0), sum::of(&head[tcp..]));
        Some(Cutter { work, head, at: 0, number: 0, ip_sum, tcp_sum, sequence, flags, id })
    }

    /// Writes the next frame of `packet`, the one it was made for, into
    /// `out`: its length; `None` once there are no more, or if `out` is too
    /// short for one. With `finish` its TCP checksum is made; without, that
    /// is the card's to do, by the work that [`Cutter::frame_work`] says.
    pub fn next(&mut self, packet: &[u8], out: &mut [u8], finish: bool) -> Option<usize> {
        let rest = packet.get(self.head.len() + self.at..)?;
        if rest.is_empty() && self.number > 0 {
            return None;
        }
        let part = &rest[..rest.len().min(usize::from(self.work.cut))];
        let last = part.len() == rest.len();
        let (ip, tcp) =
            (usize::from(self.work.headers.ip), usize::from(self.work.headers.transport));
        let head = self.head.len();
        let frame = out.get_mut(..head + part.len())?;
        frame[..head].copy_from_slice(&self.head);
        frame[head..].copy_from_slice(part);
        let segment = (frame.len() - tcp) as u16;
        if self.work.headers.v6 {
            let len = ((frame.len() - ip - 40) as u16).to_be_bytes();
            frame[ip + 4..ip + 6].copy_from_slice(&len);
        } else {
            let len = (frame.len() - ip) as u16;
            let id = self.id.wrapping_add(self.number);
            let sum = !sum::join(self.ip_sum, sum::join(len, id));
            frame[ip + 2..ip + 4].copy_from_slice(&len.to_be_bytes());
            frame[ip + 4..ip + 6].copy_from_slice(&id.to_be_bytes());
            frame[ip + 10..ip + 12].copy_from_slice(&sum.to_be_bytes());
        }
        let sequence = self.sequence.wrapping_add(self.at as u32).to_be_bytes();
        // What ends the data ends its last frame, and what the first frame
        // says of congestion is said once (RFC 3168, section 6.1.2).
        let mut flags = self.flags;
        if !last {
            flags &= !(FIN | PSH);
        }
        if self.number > 0 {
            flags &= !CWR;
        }
        frame[tcp + 4..tcp + 8].copy_from_slice(&sequence);
        frame[tcp + 13] = flags;
        if finish {
            let own = sum::join(sum::of(&sequence), sum::join(u16::from(flags), segment));
            let sum = sum::join(self.tcp_sum, sum::join(own, sum::of(part)));
            frame[tcp + 16..tcp + 18].copy_from_slice(&field(Transport::Tcp, sum));
        }
        self.at += part.len();
        self.number = self.number.wrapping_add(1);
        Some(frame.len())
    }

    /// Whether every frame of `packet` was written.
    pub fn is_done(&self, packet: &[u8]) -> bool {
        self.number > 0 && self.head.len() + self.at >= packet.len()
    }

    /// What each frame still needs when its checksum is not made here.
    pub fn frame_work(&self) -> Work {
        Work { cut: 0, ..self.work }
    }
}
