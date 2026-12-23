// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is said of a packet as it goes from one hand to the next: a card, a
//! stack, a bridge.

use crate::headers::IP_MOST;
use crate::work::Work;

/// The bytes of an Ethernet header, and of a VLAN's tag in it.
const ETHERNET: usize = 14;
const VLAN_TAG: usize = 4;

/// The bytes of the longest packet between a stack and its link, with an
/// Ethernet header that has a VLAN tag.
pub const LARGE: usize = ETHERNET + VLAN_TAG + IP_MOST;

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

/// Where the IP header of `frame`, an Ethernet one that may have a VLAN tag,
/// is: `None` if it holds something else.
pub fn ip_at(frame: &[u8]) -> Option<usize> {
    let kind = |at: usize| frame.get(at..at + 2);
    let is_ip = |at: usize| matches!(kind(at), Some([0x08, 0x00] | [0x86, 0xdd]));
    let tag_at = ETHERNET - 2;
    if is_ip(tag_at) {
        return Some(ETHERNET);
    }
    let tagged = kind(tag_at) == Some(&[0x81, 0x00]) && is_ip(tag_at + VLAN_TAG);
    tagged.then_some(ETHERNET + VLAN_TAG)
}
