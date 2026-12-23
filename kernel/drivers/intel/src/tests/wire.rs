// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the simulated cards share: the card's side of cutting packets and
//! making their checksums; and, on igb and ixgbe, advanced descriptors and
//! vectors that mask themselves.

use std::vec::Vec;

use radix_packet::{Cutter, Headers, LARGE, Work};

use super::{read_mem, u64_at, write_mem};

/// The bytes of a slot.
const SLOT: usize = 2048;

/// A transmit queue as the card sees it, and what it sent.
#[derive(Default)]
pub struct Sender {
    /// The last context: the lengths of the headers, their kinds, and how
    /// to cut.
    context: Option<(u32, u32, u32)>,
    /// How many contexts came.
    pub contexts: usize,
    /// Whether a packet must say that its context is to be looked at.
    says_context: bool,
    pub sent: Vec<Vec<u8>>,
}

impl Sender {
    /// One whose packets say that their context is to be looked at.
    pub fn saying_context() -> Sender {
        Sender { says_context: true, ..Sender::default() }
    }

    /// Sends what is in the ring at `base` of `count` descriptors from
    /// `head` to `tail`.
    pub fn send(&mut self, base: u64, count: usize, mut head: usize, tail: usize) {
        let mut packet = Vec::new();
        while head != tail {
            let at = base + (head * 16) as u64;
            head = (head + 1) % count;
            let word = u64_at(at + 8);
            assert_ne!(word & (1 << 29), 0, "an advanced descriptor");
            if (word >> 20) & 0xf == 2 {
                assert!(packet.is_empty(), "a context in the middle of a packet");
                self.context = Some((u64_at(at) as u32, word as u32, (word >> 32) as u32));
                self.contexts += 1;
                continue;
            }
            assert_eq!((word >> 20) & 0xf, 3, "a data descriptor");
            assert_ne!(word & (1 << 25), 0, "the frame check sequence is to be made");
            let (ends, reports) = (word & (1 << 24) != 0, word & (1 << 27) != 0);
            assert_eq!(ends, reports, "the last descriptor of a packet alone reports");
            packet.extend(read_mem(u64_at(at), (word & 0xffff) as usize));
            if ends {
                self.finish(core::mem::take(&mut packet), word);
                // The write-back: DD in the status.
                write_mem(at + 8, &[0, 0, 0, 0, 1, 0, 0, 0]);
            }
        }
        assert!(packet.is_empty(), "half a packet");
    }

    /// Puts `packet` on the wire as `word`, the second half of its
    /// descriptors, says.
    fn finish(&mut self, packet: Vec<u8>, word: u64) {
        let told = (word >> 46) as usize;
        let (cuts, ip_sum, sum) =
            (word & (1 << 31) != 0, word & (1 << 40) != 0, word & (1 << 41) != 0);
        if !sum {
            assert!(!cuts && !ip_sum);
            assert_eq!(told, packet.len(), "the packet's length");
            self.sent.push(packet);
            return;
        }
        assert_eq!(word & (1 << 39) != 0, self.says_context);
        let (lengths, kind, cut) = self.context.expect("a context");
        let asked = Asked {
            ip: (lengths >> 9) as usize & 0x7f,
            network: lengths as usize & 0x1ff,
            v6: kind & (1 << 10) == 0,
            tcp: kind & (1 << 11) != 0,
            ip_sum,
            cut: cuts.then_some(Cut {
                piece: (cut >> 16) as u16,
                transport: (cut >> 8) as usize & 0xff,
                payload: told,
            }),
        };
        if !cuts {
            assert_eq!(told, packet.len(), "the packet's length");
        }
        asked.finish(packet, &mut self.sent);
    }
}

/// What a card's descriptors say of a packet that it is to finish.
pub struct Asked {
    /// Where the packet's IP header is, and how long that is.
    pub ip: usize,
    pub network: usize,
    pub v6: bool,
    pub tcp: bool,
    /// Whether the IPv4 header's checksum is to be made.
    pub ip_sum: bool,
    pub cut: Option<Cut>,
}

/// How a packet is to be cut.
pub struct Cut {
    /// The most bytes of payload in a frame.
    pub piece: u16,
    /// The length of the TCP header, and of the payload.
    pub transport: usize,
    pub payload: usize,
}

impl Asked {
    /// Puts the frames that `packet` becomes in `sent`, once it is seen that
    /// all that is asked is so.
    pub fn finish(&self, mut packet: Vec<u8>, sent: &mut Vec<Vec<u8>>) {
        let ip = self.ip;
        assert_eq!(packet[ip] >> 4, if self.v6 { 6 } else { 4 });
        if self.cut.is_some() {
            // The card fills in what each frame has its own of.
            let whole = packet.len() - ip;
            if self.v6 {
                assert_eq!(packet[ip + 4..ip + 6], [0; 2], "no length");
                packet[ip + 4..ip + 6].copy_from_slice(&((whole - 40) as u16).to_be_bytes());
            } else {
                assert!(self.ip_sum, "the IPv4 checksum is to be made");
                assert_eq!(packet[ip + 2..ip + 4], [0; 2], "no length");
                assert_eq!(packet[ip + 10..ip + 12], [0; 2], "no checksum");
                packet[ip + 2..ip + 4].copy_from_slice(&(whole as u16).to_be_bytes());
            }
        }
        let (headers, end) = Headers::find(&packet, ip).expect("TCP or UDP");
        assert_eq!(end, packet.len());
        let transport = usize::from(headers.transport);
        assert_eq!(transport, ip + self.network, "where TCP's or UDP's header is");
        assert_eq!(headers.protocol == radix_packet::Transport::Tcp, self.tcp);
        let covered = if self.cut.is_some() { 0 } else { packet.len() - transport };
        let field = packet[headers.sum_at()..headers.sum_at() + 2].to_vec();
        assert_eq!(field, headers.pseudo(&packet, covered).to_be_bytes(), "the pseudo-header");
        let Some(cut) = &self.cut else {
            Work { headers, cut: 0 }.finish(&mut packet);
            sent.push(packet);
            return;
        };
        let payload = usize::from(headers.payload);
        assert_eq!(cut.payload, packet.len() - payload, "the payload's length");
        assert_eq!(cut.transport, payload - transport, "the TCP header's length");
        let mut cutter = Cutter::new(&packet, Work { headers, cut: cut.piece }).unwrap();
        let mut out = std::vec![0; LARGE];
        while let Some(len) = cutter.next(&packet, &mut out, true) {
            sent.push(out[..len].to_vec());
        }
    }
}

/// Writes `frame` to the ring at `base` of `count` descriptors from `head`
/// on, with `status` in its last descriptor besides that it is done: the
/// new head, or none if the card has too few of them before `tail`.
pub fn receive(
    (base, count): (u64, usize),
    head: usize,
    tail: usize,
    frame: &[u8],
    status: u32,
) -> Option<usize> {
    let pieces = frame.len().div_ceil(SLOT);
    if (tail + count - head) % count < pieces {
        return None;
    }
    let mut index = head;
    for (number, piece) in frame.chunks(SLOT).enumerate() {
        let at = base + (index * 16) as u64;
        assert_eq!(u64_at(at + 8), 0, "no header buffer");
        write_mem(u64_at(at), piece);
        let ends = if number + 1 == pieces { 0x02 | status } else { 0 };
        // The write-back: packet type and hash (none), then the status and
        // errors, the length and the VLAN tag.
        write_mem(at, &[0; 8]);
        write_mem(at + 8, &(0x01 | ends).to_le_bytes());
        write_mem(at + 12, &(piece.len() as u16).to_le_bytes());
        write_mem(at + 14, &[0, 0]);
        index = (index + 1) % count;
    }
    Some(index)
}

/// A card's vectors in its MSI-X mode.
#[derive(Default)]
pub struct Vectors {
    causes: u32,
    pub unmasked: u32,
    /// Those that clear their cause, and mask themselves, when they are
    /// raised.
    pub clear: u32,
    pub mask: u32,
    /// Those raised, in order.
    pub raised: Vec<u32>,
}

impl Vectors {
    /// Something happened that `entry`, a byte of IVAR, has a vector for.
    pub fn cause(&mut self, entry: u8) {
        if entry & 0x80 != 0 {
            self.causes |= 1 << (entry & 0x1f);
            self.raise();
        }
    }

    pub fn unmask(&mut self, vectors: u32) {
        self.unmasked |= vectors;
        self.raise();
    }

    fn raise(&mut self) {
        let now = self.causes & self.unmasked;
        self.raised.extend((0..32).filter(|vector| now & (1 << vector) != 0));
        self.causes &= !(now & self.clear);
        self.unmasked &= !(now & self.mask);
    }
}
