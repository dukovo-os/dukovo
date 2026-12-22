// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Queues of packets between interfaces: what a VLAN, a bridge or a LAN
//! port hands another interface's stack or link (ADRs 0333 and 0944).
//!
//! A packet is up to [`LARGE`](crate::LARGE) bytes, with a note of how it is
//! cut into frames (ADR 0674), so a queue is a ring of bytes rather than of
//! frames: each packet lies in one piece, after the one before it or, where
//! that leaves no room before the ring's end, at its start.

use core::ops::Range;

use crate::layer2::VLAN_TAG;
use crate::{Note, Taken};

/// A packet to put in a queue: its bytes in up to three pieces, so that a
/// VLAN's tag goes in or out without another copy, and what is known of it.
#[derive(Clone, Copy, Debug)]
pub struct Packet<'a> {
    parts: [&'a [u8]; 3],
    note: Note,
}

impl<'a> Packet<'a> {
    /// The packet `bytes`, as it is.
    pub fn new(bytes: &'a [u8], note: Note) -> Packet<'a> {
        Packet { parts: [bytes, &[], &[]], note }
    }

    /// The frame `bytes` with the VLAN tag `tag` after its addresses:
    /// `None` if it is shorter than those and its type.
    pub fn tagged(bytes: &'a [u8], note: Note, tag: &'a [u8; VLAN_TAG]) -> Option<Packet<'a>> {
        let (addresses, rest) = bytes.split_at_checked(crate::layer2::ADDRESSES)?;
        let note = note.moved(VLAN_TAG as i16)?;
        (rest.len() >= 2).then_some(Packet { parts: [addresses, tag, rest], note })
    }

    /// The frame `bytes`, which has a VLAN tag, without it: `None` if it
    /// has none.
    pub fn untagged(bytes: &'a [u8], note: Note) -> Option<Packet<'a>> {
        crate::layer2::vlan_of(bytes)?;
        let (addresses, rest) = bytes.split_at_checked(crate::layer2::ADDRESSES)?;
        let note = note.moved(-(VLAN_TAG as i16))?;
        Some(Packet { parts: [addresses, rest.get(VLAN_TAG..)?, &[]], note })
    }

    /// The frame `bytes`, but from the MAC address `mac`: `None` if it is
    /// shorter than its addresses.
    pub fn from_address(bytes: &'a [u8], note: Note, mac: &'a [u8; 6]) -> Option<Packet<'a>> {
        let (addresses, rest) = bytes.split_at_checked(crate::layer2::ADDRESSES)?;
        Some(Packet { parts: [&addresses[..6], mac, rest], note })
    }

    /// The frame `bytes`, but to the MAC address `mac`: `None` if it is
    /// shorter than that.
    pub fn to_address(bytes: &'a [u8], note: Note, mac: &'a [u8; 6]) -> Option<Packet<'a>> {
        Some(Packet { parts: [mac, bytes.get(6..)?, &[]], note })
    }

    /// Its bytes, in the pieces they are in.
    pub fn parts(&self) -> [&'a [u8]; 3] {
        self.parts
    }

    /// What is known of it.
    pub fn note(&self) -> Note {
        self.note
    }

    /// How many bytes it has.
    fn len(&self) -> usize {
        self.parts.iter().map(|part| part.len()).sum()
    }
}

/// Where a packet is in a queue's ring.
#[derive(Clone, Copy, Debug, Default)]
pub struct Place {
    at: usize,
    len: usize,
    note: Note,
}

/// A queue of packets, in `bytes` that its owner gives it, with a place in
/// `places` for each.
pub struct Queue<B, P> {
    bytes: B,
    places: P,
    first: usize,
    count: usize,
}

impl<B: AsRef<[u8]> + AsMut<[u8]>, P: AsRef<[Place]> + AsMut<[Place]>> Queue<B, P> {
    /// An empty queue that holds as many packets as `places` has room for,
    /// and as long as `bytes` has.
    pub const fn new(bytes: B, places: P) -> Queue<B, P> {
        Queue { bytes, places, first: 0, count: 0 }
    }

    /// The place of the packet `after` places after the oldest, if there
    /// is one.
    fn place(&self, after: usize) -> Option<Place> {
        let places = self.places.as_ref();
        (after < self.count).then(|| places[(self.first + after) % places.len()])
    }

    /// Where a packet of `len` bytes goes, if there is room for it.
    fn room(&self, len: usize) -> Option<Range<usize>> {
        if self.count == self.places.as_ref().len() {
            return None;
        }
        let size = self.bytes.as_ref().len();
        let Some(newest) = self.count.checked_sub(1).and_then(|last| self.place(last)) else {
            return (len <= size).then_some(0..len);
        };
        let (oldest, tail) = (self.place(0)?.at, newest.at + newest.len);
        if newest.at < oldest {
            // It went round: what is free is up to the oldest.
            return (len <= oldest - tail).then_some(tail..tail + len);
        }
        if len <= size - tail {
            return Some(tail..tail + len);
        }
        (len <= oldest).then_some(0..len)
    }

    /// Puts `packet` in: false, and it is lost, if there is no room for it
    /// or it has no bytes.
    pub fn push(&mut self, packet: &Packet<'_>) -> bool {
        let len = packet.len();
        let Some(room) = (len > 0).then(|| self.room(len)).flatten() else { return false };
        let at = room.start;
        let mut rest = &mut self.bytes.as_mut()[room];
        for part in packet.parts {
            let (here, after) = rest.split_at_mut(part.len());
            here.copy_from_slice(part);
            rest = after;
        }
        self.add(Place { at, len, note: packet.note });
        true
    }

    /// Puts a packet of `len` bytes in that `write` writes, of which
    /// nothing more is known: `None` if there is no room for it, else
    /// whether `write` wrote it, and it is in.
    pub fn push_with(&mut self, len: usize, write: impl FnOnce(&mut [u8]) -> bool) -> Option<bool> {
        let room = (len > 0).then(|| self.room(len)).flatten()?;
        let at = room.start;
        let wrote = write(&mut self.bytes.as_mut()[room]);
        if wrote {
            self.add(Place { at, len, note: Note::default() });
        }
        Some(wrote)
    }

    /// Adds the place of the newest packet, for which there is room.
    fn add(&mut self, place: Place) {
        let places = self.places.as_mut();
        let at = (self.first + self.count) % places.len();
        places[at] = place;
        self.count += 1;
    }

    /// The oldest packet, if one waits.
    pub fn oldest(&self) -> Option<&[u8]> {
        let Place { at, len, .. } = self.place(0)?;
        Some(&self.bytes.as_ref()[at..at + len])
    }

    /// Copies the oldest packet into `out`, cut to its length, and lets it
    /// go.
    pub fn pop(&mut self, out: &mut [u8]) -> Option<Taken> {
        let note = self.place(0)?.note;
        let packet = self.oldest()?;
        let len = packet.len().min(out.len());
        out[..len].copy_from_slice(&packet[..len]);
        self.drop_oldest();
        Some(Taken { len, note })
    }

    /// Lets the oldest packet go.
    pub fn drop_oldest(&mut self) {
        if self.count > 0 {
            self.first = (self.first + 1) % self.places.as_ref().len();
            self.count -= 1;
        }
    }

    /// Whether it has no room for a packet of `len` bytes.
    pub fn is_full(&self, len: usize) -> bool {
        self.room(len).is_none()
    }

    /// Lets every packet go.
    pub fn clear(&mut self) {
        self.count = 0;
    }
}
