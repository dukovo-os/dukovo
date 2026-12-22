// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Lanes, checksums and long packets on the simulated 82576, I350, X540 and
//! X710.

use std::boxed::Box;
use std::sync::Arc;
use std::vec::Vec;

use radix_nic::{Error, LARGE, Lane as _, Nic, Note, Spread, Taken, Work};
use radix_packet::{Cutter, Headers, is_sound};

use super::{i40e, igb, ixgbe};
use crate::i40e::{Chip, Mac, Socket};
use crate::{Card as Running, Interrupt, Lane};

/// One of the simulated cards.
pub enum Sim {
    Igb(Arc<igb::Card>, crate::igb::Mac),
    Ixgbe(Arc<ixgbe::Card>),
    I40e(Arc<i40e::card::Card>),
}

/// A connection's checksum, seen and right, in a descriptor's status.
const SUM_SEEN: u64 = 0x20 | 0x40;
/// The same on an X710: it looked, at a TCP packet over IPv4.
const SUM_SEEN_I40E: u64 = (1 << 3) | (26 << 30);

impl Sim {
    /// Those of the families whose link and lights are registers.
    pub fn by_registers() -> [Sim; 3] {
        let apart = igb::Card::of(igb::IGB);
        let paired = igb::Card::of(igb::Variant { apart: false, ..igb::IGB });
        [
            Sim::Igb(apart, crate::igb::Mac::I82576),
            Sim::Igb(paired, crate::igb::Mac::I350),
            Sim::Ixgbe(ixgbe::Card::new(crate::ixgbe::Mac::X540)),
        ]
    }

    pub fn all() -> impl Iterator<Item = Sim> {
        let x710 = Sim::I40e(i40e::card::Card::new(Chip::X710));
        Sim::by_registers().into_iter().chain([x710])
    }

    /// Starts one of [`Sim::by_registers`] with `lanes` lanes.
    pub fn open(&self, lanes: usize) -> (Running, Vec<Lane>) {
        let mut given = Vec::new();
        let card = self.open_with(lanes, &mut |lane| {
            given.push(lane);
            true
        });
        (card.unwrap(), given)
    }

    fn open_with(
        &self,
        lanes: usize,
        give: &mut dyn FnMut(Lane) -> bool,
    ) -> Result<Running, Error> {
        match self {
            Sim::Igb(card, mac) => igb::start_as(card, *mac, spread(lanes), give),
            Sim::Ixgbe(card) => ixgbe::start_with(card, spread(lanes), give),
            Sim::I40e(_) => unreachable!("one with a jack of its own"),
        }
    }

    fn start(&self, lanes: usize) -> (Box<dyn Nic>, Vec<Lane>) {
        let mut given = Vec::new();
        let card = self.start_with(lanes, &mut |lane| {
            given.push(lane);
            true
        });
        (card.unwrap(), given)
    }

    fn start_with(
        &self,
        lanes: usize,
        give: &mut dyn FnMut(Lane) -> bool,
    ) -> Result<Box<dyn Nic>, Error> {
        let Sim::I40e(card) = self else {
            return self.open_with(lanes, give).map(|card| Box::new(card) as Box<dyn Nic>);
        };
        let mac = Mac { chip: Chip::X710, socket: Socket::Sfp, phy_has_lights: false };
        let (nic, _) = i40e::start_as(card, mac, spread(lanes), give)?;
        Ok(Box::new(nic))
    }

    fn deliver_to(&self, queue: usize, frame: &[u8], status: u64) -> bool {
        match self {
            Sim::Igb(card, _) => card.deliver_to(queue, frame, status as u32),
            Sim::Ixgbe(card) => card.deliver_to(queue, frame, status as u32),
            Sim::I40e(card) => card.deliver_to(queue, frame, status),
        }
    }

    /// Writes the register that says how long a frame may be.
    fn allow(&self, bytes: u32) {
        match self {
            Sim::Igb(card, _) => card.state.lock().unwrap().regs[igb::RLPML / 4] = bytes,
            Sim::Ixgbe(card) => card.state.lock().unwrap().regs[ixgbe::MAXFRS / 4] = bytes << 16,
            Sim::I40e(card) => card.with(|state| state.allow(bytes as usize)),
        }
    }

    fn sent(&self) -> Vec<Vec<u8>> {
        match self {
            Sim::Igb(card, _) => card.sent(),
            Sim::Ixgbe(card) => card.sent(),
            Sim::I40e(card) => card.sent(),
        }
    }

    fn contexts(&self) -> usize {
        match self {
            Sim::Igb(card, _) => card.state.lock().unwrap().sender.contexts,
            Sim::Ixgbe(card) => card.state.lock().unwrap().sender.contexts,
            Sim::I40e(card) => card.with(|state| state.contexts),
        }
    }

    fn raised(&self) -> Vec<u32> {
        match self {
            Sim::Igb(card, _) => core::mem::take(&mut card.state.lock().unwrap().vectors.raised),
            Sim::Ixgbe(card) => core::mem::take(&mut card.state.lock().unwrap().vectors.raised),
            Sim::I40e(card) => card.raised(),
        }
    }

    /// Has register `offset` hold `value`.
    pub fn set(&self, offset: usize, value: u32) {
        match self {
            Sim::Igb(card, _) => card.state.lock().unwrap().regs[offset / 4] = value,
            Sim::Ixgbe(card) => card.state.lock().unwrap().regs[offset / 4] = value,
            Sim::I40e(card) => card.set(offset, value),
        }
    }

    pub fn reg(&self, offset: usize) -> u32 {
        match self {
            Sim::Igb(card, _) => card.reg(offset),
            Sim::Ixgbe(card) => card.reg(offset),
            Sim::I40e(card) => card.reg(offset),
        }
    }

    fn hold(&self, holds: bool) {
        match self {
            Sim::Igb(card, _) => card.hold(holds),
            Sim::Ixgbe(card) => card.hold(holds),
            Sim::I40e(card) => card.hold(holds),
        }
    }

    /// Where receive queue `n`'s control register is.
    fn control(&self, n: usize) -> usize {
        match self {
            Sim::Igb(..) if n < 4 => 0x2828 + 0x100 * n,
            Sim::Igb(..) => 0xc028 + 0x40 * n,
            Sim::Ixgbe(_) => 0x1028 + 0x40 * n,
            Sim::I40e(_) => i40e::card::QRX_ENA + 4 * n,
        }
    }
}

fn spread(lanes: usize) -> Interrupt {
    Interrupt::Lanes(Spread::new(lanes, core::array::from_fn(|n| n as u8)))
}

/// A TCP or UDP packet of `len` bytes of payload, its checksums not made.
pub fn packet(vlan: bool, v6: bool, tcp: bool, len: usize) -> (Vec<u8>, usize) {
    let mut packet = std::vec![2u8; 12];
    if vlan {
        packet.extend([0x81, 0, 0, 7]);
    }
    packet.extend(if v6 { [0x86, 0xdd] } else { [0x08, 0x00] });
    let ip = packet.len();
    let transport = if tcp { 32 } else { 8 };
    let segment = transport + len;
    if v6 {
        packet.extend([0x60, 0, 0, 0]);
        packet.extend((segment as u16).to_be_bytes());
        packet.extend([if tcp { 6 } else { 17 }, 64]);
        packet.extend((0..32).map(|n| n * 7));
    } else {
        packet.extend([0x45, 0]);
        packet.extend((20 + segment as u16).to_be_bytes());
        packet.extend([0x33, 0x44, 0x40, 0, 64, if tcp { 6 } else { 17 }, 0, 0]);
        packet.extend([192, 0, 2, 9, 198, 51, 100, 3]);
        let sum = !radix_packet::sum::of(&packet[ip..]);
        packet[ip + 10..ip + 12].copy_from_slice(&sum.to_be_bytes());
    }
    packet.extend([0x9c, 0x40, 0x01, 0xbb]);
    if tcp {
        packet.extend([0xff, 0xff, 0xf0, 0, 1, 2, 3, 4, 0x80, 0x18, 0x10, 0, 0xaa, 0xbb, 0, 0]);
        packet.extend([1, 1, 8, 10, 0, 0, 0, 9, 0, 0, 0, 5]);
    } else {
        packet.extend((segment as u16).to_be_bytes());
        packet.extend([0xaa, 0xbb]);
    }
    packet.extend((0..len).map(|n| (n * 31 / 7) as u8));
    (packet, ip)
}

/// The frames of `packet` as the machine would cut them itself.
fn frames(packet: &[u8], work: Work) -> Vec<Vec<u8>> {
    if work.cut == 0 {
        let mut frame = packet.to_vec();
        work.finish(&mut frame);
        return std::vec![frame];
    }
    let mut cutter = Cutter::new(packet, work).unwrap();
    let mut out = std::vec![0; LARGE];
    let mut frames = Vec::new();
    while let Some(len) = cutter.next(packet, &mut out, true) {
        frames.push(out[..len].to_vec());
    }
    frames
}

#[test]
fn each_queue_feeds_its_lane_and_raises_its_vector() {
    for sim in Sim::all() {
        let (mut card, mut lanes) = sim.start(8);
        assert_eq!(lanes.len(), 8);
        let mut into = std::vec![0; LARGE];
        assert_eq!(sim.raised(), [0; 0]);
        for (number, lane) in lanes.iter_mut().enumerate() {
            for n in 0..3 {
                assert!(sim.deliver_to(number, &igb::frame(100 * number + n), 0));
            }
            let vector = number as u32 + 1;
            assert_eq!(sim.raised(), [vector], "once, until the queue is empty");
            for n in 0..3 {
                let frame = igb::frame(100 * number + n);
                let note = Note { checked: false, work: None };
                assert_eq!(lane.take(&mut into), Some(Taken { len: frame.len(), note }));
                assert_eq!(into[..frame.len()], frame);
            }
            assert!(sim.deliver_to(number, &igb::frame(1), 0));
            assert_eq!(sim.raised(), [0; 0]);
            assert!(lane.take(&mut into).is_some());
            assert_eq!(lane.take(&mut into), None);
            assert_eq!(sim.raised(), [vector], "for the frame that came meanwhile");
            assert_eq!(lane.take(&mut into), None);
            assert_eq!(sim.raised(), [0; 0]);
        }
        assert_eq!(card.take(&mut into), None);
    }
}

#[test]
fn a_lane_goes_round_its_ring() {
    for sim in Sim::all() {
        let (_card, mut lanes) = sim.start(2);
        let mut into = std::vec![0; LARGE];
        for n in 0..1500 {
            assert!(sim.deliver_to(1, &igb::frame(n), 0), "frame {n}");
            let taken = lanes[1].take(&mut into).unwrap();
            assert_eq!(into[..taken.len], igb::frame(n));
            if n % 64 == 0 {
                lanes[1].flush();
            }
        }
        assert_eq!(lanes[1].dropped(), 0);
    }
}

#[test]
fn frames_are_spread_by_their_hash() {
    for sim in Sim::by_registers() {
        let (card, lanes) = sim.start(3);
        assert_eq!(lanes.len(), 3);
        assert_eq!(sim.reg(0x5c00), 0x0002_0100);
        assert_eq!(sim.reg(0x5c04), 0x0100_0201);
        assert_eq!(sim.reg(0x5c00 + 124), 0x0100_0201);
        assert_eq!((sim.reg(0x5c80), sim.reg(0x5ca4)), (0x0302_0100, 0x2726_2524));
        assert_eq!(sim.reg(0x5818) >> 16, 0x00f3, "addresses, and TCP's and UDP's ports");
        assert_ne!(sim.reg(0x5818) & 3, 0);
        drop(card);
    }
    let sim = Sim::I40e(i40e::card::Card::new(Chip::X710));
    let _running = sim.start(3);
    let (table, key, kinds) = (0x24_0000, 0x24_4800, 0x24_5900);
    assert_eq!((sim.reg(table), sim.reg(table + 128)), (0x0002_0100, 0x0100_0201));
    assert_eq!(sim.reg(table + 127 * 128), 0x0100_0201, "512 entries");
    assert_eq!((sim.reg(key), sim.reg(key + 9 * 128)), (0x0302_0100, 0x2726_2524));
    assert_eq!((sim.reg(kinds), sim.reg(kinds + 128)), (0x8000_0000, 0x0000_7a1e));
}

#[test]
fn a_lane_let_go_turns_its_queue_off() {
    for sim in Sim::all() {
        let (_card, mut lanes) = sim.start(6);
        lanes.pop();
        assert_eq!(sim.reg(sim.control(5)), 0);
        assert_ne!(sim.reg(sim.control(4)), 0);
        assert!(!sim.deliver_to(5, &igb::frame(1), 0));
    }
}

#[test]
fn a_card_is_stopped_if_a_lane_finds_no_room() {
    for sim in Sim::all() {
        let mut given = Vec::new();
        let card = sim.start_with(4, &mut |lane| {
            given.push(lane);
            given.len() < 3
        });
        assert!(matches!(card, Err(Error::NoMemory)));
        assert_eq!(sim.reg(0x18) & igb::DRV_LOAD, 0, "given back to its firmware");
        assert!(!sim.deliver_to(0, &igb::frame(1), 0));
    }
}

#[test]
fn the_cards_word_is_taken_for_a_checksum_that_is_right() {
    let taken = |sim: &Sim, status: u64| {
        let (_card, mut lanes) = sim.start(1);
        assert!(sim.deliver_to(0, &igb::frame(1), status));
        lanes[0].take(&mut std::vec![0; LARGE]).unwrap().note.checked
    };
    for sim in Sim::all() {
        let (seen, errors) = match sim {
            Sim::Igb(..) => (SUM_SEEN, [0x2000_0000, 0x4000_0000, 0x04]),
            Sim::Ixgbe(_) => (SUM_SEEN, [0x4000_0000, 0x8000_0000, 0xc000_0000]),
            Sim::I40e(_) => (SUM_SEEN_I40E, [1 << 22, 1 << 23, 1 << 15]),
        };
        assert!(taken(&sim, seen));
        assert!(!taken(&sim, 0), "not looked at");
        for error in errors {
            assert!(!taken(&sim, seen | error), "{error:#x}: for the stack to look at");
        }
    }
}

#[test]
fn a_frame_longer_than_any_is_dropped_whole() {
    for sim in Sim::all() {
        let (_card, mut lanes) = sim.start(1);
        let mut into = std::vec![0; LARGE];
        // A card that takes what it was not told to.
        sim.allow(16_000);
        assert!(sim.deliver_to(0, &[7; 10_000], 0));
        assert!(sim.deliver_to(0, &igb::frame(9), 0));
        let taken = lanes[0].take(&mut into).unwrap();
        assert_eq!(into[..taken.len], igb::frame(9));
        assert_eq!(lanes[0].dropped(), 1);
    }
}

#[test]
fn a_card_takes_and_sends_frames_as_long_as_it_is_told() {
    for sim in Sim::all() {
        let (mut card, mut lanes) = sim.start(1);
        let longest = card.longest();
        let expected = match sim {
            Sim::Igb(..) => 9_234,
            Sim::Ixgbe(_) => 9_728,
            Sim::I40e(_) => 9_724,
        };
        assert_eq!(longest, expected);
        let mut into = std::vec![0; LARGE];
        for now in [1_518, longest, 4_018, 1_298, 1_518] {
            card.set_longest(now).unwrap();
            // As long as allowed, with a VLAN tag, and one byte longer.
            for (len, fits) in [(now, true), (now + 1, false)] {
                let (frame, _) = packet(true, false, true, len - 70);
                assert_eq!(frame.len(), len);
                // An X710 takes all that it can, and leaves it to the stack.
                let comes = fits || matches!(sim, Sim::I40e(_)) && now != longest;
                assert_eq!(sim.deliver_to(0, &frame, 0), comes, "{len} of {now}");
                if comes {
                    let taken = lanes[0].take(&mut into).unwrap();
                    assert_eq!(into[..taken.len], frame);
                    lanes[0].flush();
                }
                assert!(card.can_send());
                assert_eq!(card.send(&frame), fits, "{len} of {now}");
                card.flush();
                assert_eq!(sim.sent(), if fits { std::vec![frame] } else { Vec::new() });
            }
        }
        assert_eq!(lanes[0].dropped(), 0);
        assert_eq!(card.set_longest(longest + 1), Err(Error::Unsupported("such long frames")));
    }
}

#[test]
fn a_long_packet_is_cut_into_long_frames() {
    for sim in Sim::all() {
        let (mut card, _lanes) = sim.start(1);
        card.set_longest(9_018).unwrap();
        let (packet, ip) = packet(false, false, true, 60_000);
        let work = Work::of(&packet, ip, 8_948).unwrap();
        assert!(card.can_send() && card.send_with(&packet, work));
        card.flush();
        let sent = sim.sent();
        assert_eq!(sent.iter().map(Vec::len).max(), Some(8_948 + 66));
        assert_eq!(sent, frames(&packet, work));
    }
}

#[test]
fn the_card_makes_checksums_and_cuts_packets() {
    for sim in Sim::all() {
        let (mut card, _lanes) = sim.start(2);
        assert!(card.offloads().checksums && card.offloads().cut == LARGE);
        for vlan in [false, true] {
            for v6 in [false, true] {
                let kinds = [(true, 0), (true, 1), (true, 1200), (false, 0), (false, 900)];
                for (tcp, len) in kinds {
                    let (packet, ip) = packet(vlan, v6, tcp, len);
                    let work = Work::of(&packet, ip, 0).unwrap();
                    assert!(card.can_send() && card.send_with(&packet, work));
                    card.flush();
                    assert_eq!(sim.sent(), frames(&packet, work));
                }
                // More than one frame, as long as any, and one that is a
                // frame after all.
                for len in [1429, 20_000, 65_535 - 72, 1428] {
                    let (packet, ip) = packet(vlan, v6, true, len);
                    let work = Work::of(&packet, ip, 1428).unwrap();
                    assert!(card.can_send() && card.send_with(&packet, work));
                    card.flush();
                    let sent = sim.sent();
                    assert_eq!(sent, frames(&packet, work));
                    assert!(sent.iter().all(|frame| is_sound(frame, ip)));
                }
            }
        }
    }
}

#[test]
fn a_context_stands_until_another_kind_of_packet_comes() {
    for sim in Sim::by_registers() {
        let (mut card, _lanes) = sim.start(1);
        let mut send = |v6: bool, len: usize| {
            let (packet, ip) = packet(false, v6, true, len);
            assert!(card.send_with(&packet, Work::of(&packet, ip, 1400).unwrap()));
            card.flush();
            sim.contexts()
        };
        assert_eq!([send(false, 100), send(false, 0), send(false, 1400)], [1, 1, 1]);
        assert_eq!([send(false, 9000), send(false, 5000), send(true, 5000)], [2, 2, 3]);
        assert!(card.send(&igb::frame(3)), "one without work needs none");
        card.flush();
        assert_eq!(sim.contexts(), 3);
        assert_eq!(sim.sent().pop(), Some(igb::frame(3)));
    }
}

#[test]
fn a_full_ring_asks_to_be_told_of_room() {
    for sim in Sim::all() {
        let (mut card, _lanes) = sim.start(1);
        sim.hold(true);
        let (packet, ip) = packet(false, false, true, 60_000);
        let work = Work::of(&packet, ip, 1428).unwrap();
        let mut count = 0;
        while card.can_send() {
            assert!(card.send_with(&packet, work));
            count += 1;
        }
        assert!(count >= 7, "{count} packets");
        card.flush();
        assert_eq!(sim.raised(), [0; 0]);
        sim.hold(false);
        assert_eq!(sim.raised(), [0], "room to send");
        assert_eq!(sim.sent().len(), count * frames(&packet, work).len());
        assert!(card.can_send());
        // Several times round the ring, with frames in between.
        for n in 0..100 {
            assert!(card.can_send() && card.send_with(&packet, work));
            assert!(card.send(&igb::frame(n)));
            card.flush();
            assert_eq!(sim.sent().len(), frames(&packet, work).len() + 1);
        }
        assert_eq!(sim.raised(), [0; 0], "no one waits for room");
    }
}

#[test]
fn work_a_card_cannot_do_is_refused() {
    let card = igb::Card::new();
    let mut igb =
        igb::start_as(&card, crate::igb::Mac::I82576, Interrupt::Polled, &mut |_| false).unwrap();
    let (long, ip) = packet(false, false, true, 5000);
    assert!(!igb.send(&long), "too long for a frame");
    let headers = Headers::find(&long, ip).unwrap().0;
    assert!(!igb.send_with(&long, Work { headers, cut: 0 }), "too long, and not to be cut");
    let (packet, ip) = packet(false, false, true, 100);
    assert!(igb.send_with(&packet, Work::of(&packet, ip, 0).unwrap()));
}

#[test]
fn a_card_with_one_queue_takes_the_checksums_word_too() {
    let card = igb::Card::new();
    let mut igb =
        igb::start_as(&card, crate::igb::Mac::I82576, Interrupt::Msi, &mut |_| false).unwrap();
    let mut into = std::vec![0; LARGE];
    assert!(card.deliver(&igb::frame(4), SUM_SEEN as u32));
    let note = Note { checked: true, work: None };
    let len = igb::frame(4).len();
    assert_eq!(igb.take(&mut into), Some(Taken { len, note }));
    assert_eq!(igb.take(&mut into), None);
}
