// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Large packets, between a stack and its link (ADR 0674).
//!
//! The stack writes TCP data in packets of up to 64 KiB, and no TCP or UDP
//! checksums. [`Waiting::push`] hands such a packet to the link: whole if
//! the link cuts it ([`Offloads::cut`]), else frame by frame, as the link
//! has room, with what the link does not do done here. What the link had no
//! room for waits in the stack's transmit buffer, and goes before anything
//! else is written there.
//!
//! [`Intake::take`] is the other way: frames from the link that follow one
//! another in a connection come out as one packet, their checksums checked.
//! The frame that ends such a run was taken from the link already, and is
//! kept for the next call.

use radix_packet::{Cutter, IP_MOST, Merge, Work, is_sound};

use crate::layer2::VLAN_TAG;
use crate::{Counted, ETHERNET_HEADER, Link, Medium};

/// The bytes of the longest packet between a stack and its link, with an
/// Ethernet header that has a VLAN tag.
pub const LARGE: usize = ETHERNET_HEADER + VLAN_TAG + IP_MOST;

/// What a link does itself for the packets it sends.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Offloads {
    /// It makes the TCP and UDP checksums of frames.
    pub checksums: bool,
    /// The longest packet it cuts into frames, making their checksums, with
    /// its Ethernet header; 0 if it cuts none.
    pub cut: usize,
}

/// What is known of a packet besides its bytes, as it goes between a stack
/// and its link, or from one interface to another.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Note {
    /// Whether its TCP or UDP checksum is known to be right, or need not be,
    /// as that of a packet that never left the machine.
    pub checked: bool,
    /// What it needs before it can be on a wire, if anything: its checksum
    /// field holds nothing of use then.
    pub work: Option<Work>,
}

impl Note {
    /// The note of a frame that was made here, whole.
    pub const MADE: Note = Note { checked: true, work: None };

    /// How many frames `packet`, which it is of, is on a wire.
    pub fn frames(&self, packet: &[u8]) -> usize {
        self.work.map_or(1, |work| work.frames(packet))
    }

    /// How many bytes those frames have.
    pub fn bytes(&self, packet: &[u8]) -> usize {
        let headers = self.work.map_or(0, |work| usize::from(work.headers.payload));
        packet.len() + (self.frames(packet) - 1) * headers
    }

    /// How many bytes the longest of them has.
    pub fn longest(&self, packet: &[u8]) -> usize {
        match self.work {
            Some(Work { headers, cut: cut @ 1.. }) => {
                packet.len().min(usize::from(headers.payload) + usize::from(cut))
            }
            _ => packet.len(),
        }
    }

    /// The note of the packet with `by` more bytes before its IP header, or
    /// fewer, a VLAN's tag: `None` if its work cannot be done then.
    pub fn moved(self, by: i16) -> Option<Note> {
        let work = match self.work {
            Some(work) => Some(work.moved(by)?),
            None => None,
        };
        Some(Note { work, ..self })
    }
}

/// A packet received.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Taken {
    /// Its bytes.
    pub len: usize,
    /// What is known of it.
    pub note: Note,
}

impl Taken {
    /// A frame of `len` bytes, of which nothing is known.
    pub fn frame(len: usize) -> Taken {
        Taken { len, note: Note::default() }
    }
}

/// Where the IP header of `packet`, a frame of a link of `medium`, is:
/// `None` if it holds something else.
pub fn ip_at(packet: &[u8], medium: Medium) -> Option<usize> {
    if medium == Medium::Ip {
        return Some(0);
    }
    let kind = |at: usize| packet.get(at..at + 2);
    let is_ip = |at: usize| matches!(kind(at), Some([0x08, 0x00] | [0x86, 0xdd]));
    let tag_at = ETHERNET_HEADER - 2;
    if is_ip(tag_at) {
        return Some(ETHERNET_HEADER);
    }
    let tagged = kind(tag_at) == Some(&[0x81, 0x00]) && is_ip(tag_at + VLAN_TAG);
    tagged.then_some(ETHERNET_HEADER + VLAN_TAG)
}

/// A stack's packets on their way between it and its link, and the memory
/// they are in, as [`Memory`](crate::Memory) says.
pub(crate) struct Packets {
    pub receive: &'static mut [u8],
    pub ahead: &'static mut [u8],
    pub transmit: &'static mut [u8],
    pub frame: &'static mut [u8],
    pub intake: Intake,
    /// The packet at the start of `transmit` that the link has not had room
    /// for the whole of.
    pub waiting: Option<Waiting>,
}

impl Packets {
    /// Sends what is left of the packet that waits: whether `transmit` is
    /// free for another.
    pub fn send_rest<L: Link>(&mut self, link: &mut L, counted: &Counted) -> bool {
        if let Some(waiting) = &mut self.waiting {
            if !waiting.push(link, self.transmit, self.frame, counted) {
                return false;
            }
            self.waiting = None;
        }
        true
    }
}

/// A packet on its way to the link.
pub(crate) struct Waiting {
    len: usize,
    work: Option<Work>,
    /// Its frames, once it is being cut here.
    cutter: Option<Cutter>,
}

impl Waiting {
    /// A packet of `len` bytes at the start of a buffer.
    pub fn new(len: usize, work: Option<Work>) -> Waiting {
        Waiting { len, work, cutter: None }
    }

    /// Hands the packet, in `buffer`, to `link` as far as it has room, and
    /// counts what went and what was lost: false if some is left to hand
    /// over later. `scratch` is where frames cut here are made.
    pub fn push<L: Link>(
        &mut self,
        link: &mut L,
        buffer: &mut [u8],
        scratch: &mut [u8],
        counted: &Counted,
    ) -> bool {
        if !link.can_send() {
            return false;
        }
        let packet = &mut buffer[..self.len];
        let can = link.offloads();
        let Some(work) = self.work else {
            let sent = link.send(packet);
            counted.handed(sent, 1, packet.len());
            return true;
        };
        if work.cut == 0 {
            let sent = if can.checksums {
                link.send_with(packet, work)
            } else {
                work.finish(packet);
                link.send(packet)
            };
            counted.handed(sent, 1, packet.len());
            return true;
        }
        if self.cutter.is_none() {
            if packet.len() <= can.cut {
                let note = Note { checked: true, work: Some(work) };
                let sent = link.send_with(packet, work);
                counted.handed(sent, note.frames(packet), note.bytes(packet));
                return true;
            }
            self.cutter = Cutter::new(packet, work);
        }
        let Some(cutter) = &mut self.cutter else {
            counted.handed(false, 1, 0);
            return true;
        };
        while link.can_send() {
            let Some(len) = cutter.next(packet, scratch, !can.checksums) else { return true };
            let frame = &scratch[..len];
            let sent = if can.checksums {
                link.send_with(frame, cutter.frame_work())
            } else {
                link.send(frame)
            };
            counted.handed(sent, 1, len);
        }
        cutter.is_done(packet)
    }
}

/// The packets a link received, on their way to the stack.
#[derive(Default)]
pub(crate) struct Intake {
    /// The frame that did not belong to the packet before it.
    ahead: Option<Taken>,
}

impl Intake {
    /// Whether a frame is kept here.
    pub fn is_waiting(&self) -> bool {
        self.ahead.is_some()
    }

    /// Takes the next packet from `link` into `buffer`: a frame, with those
    /// that follow it joined to it. `None` when the link has none. `ahead`
    /// takes the frame after them; without room for one, nothing is joined.
    /// A TCP or UDP checksum that is not right leaves the packet's note
    /// without `checked`.
    pub fn take<L: Link>(
        &mut self,
        link: &mut L,
        buffer: &mut [u8],
        ahead: &mut [u8],
    ) -> Option<Taken> {
        let medium = link.medium();
        let verify = link.needs_checksums();
        let next = |link: &mut L, into: &mut [u8]| {
            let mut taken = link.receive(into)?;
            taken.len = taken.len.min(into.len());
            let frame = &into[..taken.len];
            taken.note.checked |=
                !verify || ip_at(frame, medium).is_none_or(|ip| is_sound(frame, ip));
            Some(taken)
        };
        let merge = |taken: &Taken, frame: &[u8]| {
            let joins = taken.note.checked && taken.note.work.is_none();
            let ip = ip_at(frame, medium).filter(|_| joins)?;
            Merge::new(frame, ip)
        };
        let first = match self.ahead.take() {
            Some(taken) => {
                buffer[..taken.len].copy_from_slice(&ahead[..taken.len]);
                taken
            }
            None => next(link, buffer)?,
        };
        if ahead.is_empty() {
            return Some(first);
        }
        let Some(mut merged) = merge(&first, &buffer[..first.len]) else { return Some(first) };
        while !merged.is_full() {
            let Some(taken) = next(link, ahead) else { break };
            let frame = &ahead[..taken.len];
            if !merge(&taken, frame).is_some_and(|other| merged.join(buffer, &other, frame)) {
                self.ahead = Some(taken);
                break;
            }
        }
        let (len, work) = merged.end(buffer);
        // One frame alone is as it came, with what pads it.
        Some(if work.is_some() { Taken { len, note: Note { checked: true, work } } } else { first })
    }
}
