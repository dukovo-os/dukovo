// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! LLDP, the Link Layer Discovery Protocol (IEEE 802.1AB): each end of a
//! cable says every half a minute who it is, so that a machine can tell
//! which port of which switch it is plugged into (ADR 0678).
//!
//! The kernel keeps the frames that a card heard ([`Heard`]) and sends the
//! machine's own; what is in them is a program's to read and write. No
//! bridge passes them on, so what a card hears is what it is plugged into.

/// The type of LLDP's frames.
pub const TYPE: [u8; 2] = [0x88, 0xcc];
/// Where they are sent: to the nearest bridge.
pub const ADDRESS: [u8; 6] = [0x01, 0x80, 0xc2, 0x00, 0x00, 0x0e];
/// The bytes before what a frame says: its addresses and its type.
pub const HEADER: usize = 14;
/// The bytes of the longest one.
pub const FRAME: usize = HEADER + 1500;
/// How many ends of a cable are kept: more than one speaks where a switch
/// that does not know LLDP passes on its frames, or a phone is in between.
pub const NEIGHBORS: usize = 4;

/// Whether `frame` is one of LLDP's, to an address that no bridge passes
/// on.
pub fn is_lldp(frame: &[u8]) -> bool {
    frame.get(12..14) == Some(&TYPE) && frame[..5] == ADDRESS[..5] && frame[5] < 0x10
}

/// The header of a frame from the MAC address `from`, before what it says.
pub fn header(from: [u8; 6]) -> [u8; HEADER] {
    let mut header = [0; HEADER];
    header[..6].copy_from_slice(&ADDRESS);
    header[6..12].copy_from_slice(&from);
    header[12..].copy_from_slice(&TYPE);
    header
}

/// A frame that is kept: how long it is, 0 if there is none, and when it was
/// heard.
#[derive(Clone, Copy, Debug, Default)]
struct Place {
    len: usize,
    at_ns: u64,
}

/// The newest frame of each neighbor that a card heard, [`NEIGHBORS`] at
/// most, in `bytes`, [`FRAME`] for each.
#[derive(Debug)]
pub struct Heard<B> {
    bytes: B,
    places: [Place; NEIGHBORS],
}

impl<B: AsRef<[u8]> + AsMut<[u8]>> Heard<B> {
    /// Nothing heard yet, to be kept in `bytes`.
    pub const fn new(bytes: B) -> Heard<B> {
        Heard { bytes, places: [Place { len: 0, at_ns: 0 }; NEIGHBORS] }
    }

    /// The frame in place `at`.
    fn frame(&self, at: usize) -> &[u8] {
        let from = at * FRAME;
        self.bytes.as_ref().get(from..from + self.places[at].len).unwrap_or_default()
    }

    /// Keeps `frame`, which was heard at `now_ns`, in place of the last one
    /// of the same neighbor, or else of the one that was heard longest ago.
    pub fn hear(&mut self, frame: &[u8], now_ns: u64) {
        let frame = &frame[..frame.len().min(FRAME)];
        let same =
            |at: &usize| !self.frame(*at).is_empty() && self.frame(*at)[6..12] == frame[6..12];
        let oldest = || (0..NEIGHBORS).min_by_key(|at| self.places[*at].at_ns);
        let at = (0..NEIGHBORS).find(same).or_else(oldest).unwrap_or(0);
        let from = at * FRAME;
        if let Some(room) = self.bytes.as_mut().get_mut(from..from + frame.len()) {
            room.copy_from_slice(frame);
            self.places[at] = Place { len: frame.len(), at_ns: now_ns };
        }
    }

    /// The frames that are kept, each with when it was heard.
    pub fn frames(&self) -> impl Iterator<Item = (u64, &[u8])> {
        let kept = (0..NEIGHBORS).filter(|at| self.places[*at].len > 0);
        kept.map(|at| (self.places[at].at_ns, self.frame(at)))
    }
}

#[cfg(test)]
mod tests {
    use std::vec::Vec;

    use super::*;

    /// What the neighbor with the MAC address that ends in `from` says.
    fn frame(from: u8, data: &[u8]) -> Vec<u8> {
        [&header([2, 0, 0, 0, 0, from])[..], data].concat()
    }

    #[test]
    fn lldp_is_told_from_other_frames() {
        let good = frame(1, b"hello");
        assert!(is_lldp(&good));
        assert!(!is_lldp(&good[..13]));
        // The two other addresses it may go to, one that bridges pass on,
        // and another protocol to the first.
        for (last, is) in [(0x00, true), (0x03, true), (0x10, false)] {
            let mut other = good.clone();
            other[5] = last;
            assert_eq!(is_lldp(&other), is);
        }
        let mut other = good;
        other[13] = 0;
        assert!(!is_lldp(&other));
    }

    #[test]
    fn the_newest_frame_of_each_neighbor_is_kept() {
        let mut heard = Heard::new(vec![0; NEIGHBORS * FRAME]);
        assert_eq!(heard.frames().count(), 0);
        heard.hear(&frame(1, b"first, and longer"), 5);
        heard.hear(&frame(2, b"second"), 6);
        heard.hear(&frame(1, b"again"), 7);
        let kept: Vec<_> = heard.frames().map(|(at, frame)| (at, frame.to_vec())).collect();
        assert_eq!(kept, [(7, frame(1, b"again")), (6, frame(2, b"second"))]);
        // The one that was heard longest ago makes room.
        for from in 3..=5 {
            heard.hear(&frame(from, &[from; 1500]), 10 + u64::from(from));
        }
        let mut from: Vec<_> = heard.frames().map(|(_, frame)| frame[11]).collect();
        from.sort_unstable();
        assert_eq!(from, [1, 3, 4, 5]);
        // One longer than there are is cut.
        heard.hear(&[&frame(9, &[9; 1500])[..], &[9; 100]].concat(), 99);
        assert!(heard.frames().any(|(at, frame)| (at, frame.len()) == (99, FRAME)));
    }
}
