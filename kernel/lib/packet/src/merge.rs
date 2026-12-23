// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Frames of one connection, joined into one packet as they come.

use crate::headers::{Headers, IP_MOST, Transport};
use crate::sum;
use crate::work::{HEADERS_MOST, Work};

/// TCP's flags that a frame others follow may have: ACK, which each has,
/// and PSH, which ends what follows it.
const ACK: u8 = 0x10;
const PSH: u8 = 0x08;

/// A packet that frames are joined to, in a buffer of the caller's from its
/// first byte: TCP segments of one connection, each the next after the one
/// before, whose headers say the same but for their numbers. The packet is
/// then what the sender's stack handed its card, or a part of it, and is cut
/// into the same frames again if it is sent on ([`Work`]).
#[derive(Clone, Copy, Debug)]
pub struct Merge {
    headers: Headers,
    /// The packet's length so far.
    len: usize,
    /// The bytes of payload in each frame but the last.
    size: u16,
    /// The sequence number after its last byte.
    next: u32,
    joined: bool,
    /// Whether nothing may follow: a frame shorter than the others came, or
    /// one that says the data is to be handed on.
    ended: bool,
}

impl Merge {
    /// A packet that starts with `frame`, whose IP header is at `ip` and
    /// whose checksum was checked. `None` for a frame that no other may be
    /// joined to: not TCP data, or with flags or IPv4 options that say
    /// something of the frame itself.
    pub fn new(frame: &[u8], ip: usize) -> Option<Merge> {
        let (headers, end) = Headers::find(frame, ip)?;
        if headers.protocol != Transport::Tcp {
            return None;
        }
        let (tcp, payload) = (usize::from(headers.transport), usize::from(headers.payload));
        // IPv4 without options, and IPv6 without extension headers.
        let plain = tcp - ip == if headers.v6 { 40 } else { 20 };
        // The joined packet gets an IPv4 checksum of its own, which must
        // not hide that a frame's was wrong.
        let sound = headers.v6 || sum::of(&frame[ip..tcp]) == 0xffff;
        let flags = frame[tcp + 13];
        let data = end - payload;
        if !plain || !sound || payload > HEADERS_MOST || flags & !PSH != ACK || data == 0 {
            return None;
        }
        Some(Merge {
            headers,
            len: end,
            // At most IP_MOST, less its headers.
            size: data as u16,
            next: sequence(frame, tcp).wrapping_add(data as u32),
            joined: false,
            ended: flags & PSH != 0,
        })
    }

    /// How many bytes the packet has.
    pub fn len(&self) -> usize {
        self.len
    }

    /// Whether it has none, which no packet is.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Whether no frame can follow it.
    pub fn is_full(&self) -> bool {
        self.ended
    }

    /// Where the headers of the packet's first frame are, and so its own.
    pub fn headers(&self) -> &Headers {
        &self.headers
    }

    /// Whether `frame`, whose headers are `its`, is of the same connection as
    /// the packet in `buffer`: it is then to wait for it, joined or not.
    pub fn is_of(&self, buffer: &[u8], its: &Headers, frame: &[u8]) -> bool {
        let mine = &self.headers;
        let ip = usize::from(mine.ip);
        let addresses = if mine.v6 { ip + 8..ip + 40 } else { ip + 12..ip + 20 };
        let ports = usize::from(mine.transport)..usize::from(mine.transport) + 4;
        mine.ip == its.ip
            && mine.v6 == its.v6
            && mine.protocol == its.protocol
            && buffer[..ip] == frame[..ip]
            && buffer[addresses.clone()] == frame[addresses]
            && buffer[ports.clone()] == frame[ports]
    }

    /// Whether `frame`, which starts `other`, comes right after the packet
    /// whose headers `buffer` starts with, and says the same in its own.
    pub fn is_next(&self, buffer: &[u8], other: &Merge, frame: &[u8]) -> bool {
        !self.ended
            && self.headers == other.headers
            && sequence(frame, usize::from(self.headers.transport)) == self.next
            && other.size <= self.size
            && self.agrees(buffer, frame)
    }

    /// Joins `frame`, which starts `other`, to the packet in `buffer`:
    /// false, with nothing changed, if it is not the next
    /// ([`Merge::is_next`]) or does not fit.
    pub fn join(&mut self, buffer: &mut [u8], other: &Merge, frame: &[u8]) -> bool {
        let payload = usize::from(self.headers.payload);
        let tcp = usize::from(self.headers.transport);
        let data = usize::from(other.size);
        let end = self.len + data;
        if end > buffer.len().min(usize::from(self.headers.ip) + IP_MOST)
            || !self.is_next(buffer, other, frame)
        {
            return false;
        }
        buffer[self.len..end].copy_from_slice(&frame[payload..payload + data]);
        self.len = end;
        self.next = other.next;
        self.joined = true;
        if other.ended {
            buffer[tcp + 13] |= PSH;
        }
        self.ended = other.ended || other.size < self.size;
        true
    }

    /// Whether the headers of `frame` say what those in `buffer` do, but for
    /// the numbers that each frame has of its own: the lengths, IPv4's
    /// identification and checksum, TCP's sequence number, PSH and
    /// checksum.
    fn agrees(&self, buffer: &[u8], frame: &[u8]) -> bool {
        let (ip, tcp) = (usize::from(self.headers.ip), usize::from(self.headers.transport));
        let payload = usize::from(self.headers.payload);
        let same = |from: usize, to: usize| buffer[from..to] == frame[from..to];
        let above = if self.headers.v6 {
            same(0, ip + 4) && same(ip + 6, tcp)
        } else {
            same(0, ip + 2) && same(ip + 6, ip + 10) && same(ip + 12, tcp)
        };
        above
            && same(tcp, tcp + 4)
            && same(tcp + 8, tcp + 13)
            && same(tcp + 14, tcp + 16)
            && same(tcp + 18, payload)
    }

    /// Ends the packet in `buffer`: its headers say how long it is now. The
    /// packet's length, and what it needs to be sent on, when it is more than
    /// one frame; one is as it came.
    pub fn end(self, buffer: &mut [u8]) -> (usize, Option<Work>) {
        if !self.joined {
            return (self.len, None);
        }
        let ip = usize::from(self.headers.ip);
        let len = self.len - ip;
        if self.headers.v6 {
            buffer[ip + 4..ip + 6].copy_from_slice(&((len - 40) as u16).to_be_bytes());
        } else {
            buffer[ip + 2..ip + 4].copy_from_slice(&(len as u16).to_be_bytes());
            buffer[ip + 10..ip + 12].fill(0);
            let sum = !sum::of(&buffer[ip..ip + 20]);
            buffer[ip + 10..ip + 12].copy_from_slice(&sum.to_be_bytes());
        }
        (self.len, Some(Work { headers: self.headers, cut: self.size }))
    }
}

/// The sequence number of the TCP header at `tcp`.
fn sequence(packet: &[u8], tcp: usize) -> u32 {
    let at = tcp + 4;
    u32::from_be_bytes([packet[at], packet[at + 1], packet[at + 2], packet[at + 3]])
}
