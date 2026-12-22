// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The igb driver against a simulated 82576: advanced descriptors, queues
//! that must be turned on, a PHY shared with firmware through SW_FW_SYNC,
//! and a link that is down after a reset until it is negotiated again,
//! as QEMU's igb has it. The same card, with igc's few differences, is
//! the I225 of [`super::igc`].

use std::sync::{Arc, Mutex};
use std::vec::Vec;

use radix_hw::{Mmio, Registers};
use radix_nic::{Error, Filtered, Nic, Receive};

use super::wire::{self, Sender, Vectors};
use super::{entry, macs, with_resources};
use crate::Card as Running;
use crate::igb::{self, Mac};
use crate::{Interrupt, Lane};

pub const MAC: [u8; 6] = [0x52, 0x54, 0x00, 0x12, 0x34, 0x63];
pub const FALLBACK: [u8; 6] = [0x02, 0, 0, 0, 0, 1];

pub const CTRL: usize = 0x0000;
pub const STATUS: usize = 0x0008;
pub const EECD: usize = 0x0010;
pub const CTRL_EXT: usize = 0x0018;
pub const MDIC: usize = 0x0020;
pub const RCTL: usize = 0x0100;
pub const RLPML: usize = 0x5004;
/// RCTL's bit that takes every unicast frame.
const UPE: u32 = 1 << 3;
pub const TCTL: usize = 0x0400;
pub const EEMNGCTL: usize = 0x1010;
pub const GPIE: usize = 0x1514;
pub const EITR0: usize = 0x1680;
pub const IVAR0: usize = 0x1700;
pub const RDBAL: usize = 0x2800;
pub const RDLEN: usize = 0x2808;
pub const SRRCTL: usize = 0x280c;
pub const RDH: usize = 0x2810;
pub const RDT: usize = 0x2818;
pub const RXDCTL: usize = 0x2828;
pub const TDBAL: usize = 0x3800;
pub const TDLEN: usize = 0x3808;
pub const TDH: usize = 0x3810;
pub const TDT: usize = 0x3818;
pub const TXDCTL: usize = 0x3828;
pub const EIMS: usize = 0x1524;
pub const EIMC: usize = 0x1528;
pub const EIAC: usize = 0x152c;
pub const EIAM: usize = 0x1530;
pub const RAL0: usize = 0x5400;
pub const RAH0: usize = 0x5404;
pub const SWSM: usize = 0x5b50;
pub const SW_FW_SYNC: usize = 0x5b5c;
pub const SIZE: usize = 0x20000;

pub const QUEUE_ENABLE: u32 = 1 << 25;
pub const DRV_LOAD: u32 = 1 << 28;

/// What sets a family's card apart from the 82576.
#[derive(Clone, Copy)]
pub struct Variant {
    /// The interrupt cause, mask set and mask clear registers.
    pub icr: usize,
    pub ims: usize,
    pub imc: usize,
    /// CTRL's reset bit.
    pub reset: u32,
    /// The internal PHY's address.
    pub phy: u32,
    /// Whether its link, once up, is at 2.5 Gb/s.
    pub fast: bool,
    /// Whether each receive queue's vector is in a register of its own, as
    /// the 82576's are, or two share one.
    pub apart: bool,
}

pub const IGB: Variant = Variant {
    icr: 0x00c0,
    ims: 0x00d0,
    imc: 0x00d8,
    reset: 1 << 26,
    phy: 1,
    fast: false,
    apart: true,
};

pub struct State {
    pub regs: Vec<u32>,
    pub icr: u32,
    pub phy_control: u16,
    pub link_up: bool,
    /// Whether its firmware holds the PHY, and never lets go.
    pub firmware_has_phy: bool,
    /// Whether its queues stay off when they are turned on.
    pub queues_stuck: bool,
    /// Its link mode, as its NVM sets CTRL_EXT at a reset.
    pub link_mode: u32,
    pub sender: Sender,
    pub vectors: Vectors,
    pub resets: u32,
    /// How many times its link was negotiated again.
    pub negotiations: u32,
}

pub struct Card {
    pub state: Mutex<State>,
    variant: Variant,
}

impl Card {
    pub fn new() -> Arc<Card> {
        Card::of(IGB)
    }

    pub fn of(variant: Variant) -> Arc<Card> {
        let state = State {
            regs: std::vec![0; SIZE / 4],
            icr: 0,
            phy_control: 0x1140,
            link_up: false,
            firmware_has_phy: false,
            queues_stuck: false,
            link_mode: 0,
            sender: Sender::default(),
            vectors: Vectors::default(),
            resets: 0,
            negotiations: 0,
        };
        let card = Arc::new(Card { state: Mutex::new(state), variant });
        card.reset();
        card
    }

    /// A reset, as QEMU's: every register as it starts, the address
    /// loaded, the link down until negotiated.
    pub fn reset(&self) {
        let mut state = self.state.lock().unwrap();
        state.regs.iter_mut().for_each(|r| *r = 0);
        state.resets += 1;
        state.vectors = Vectors::default();
        state.link_up = false;
        state.regs[RAL0 / 4] = u32::from_le_bytes([MAC[0], MAC[1], MAC[2], MAC[3]]);
        state.regs[RAH0 / 4] = u32::from(u16::from_le_bytes([MAC[4], MAC[5]])) | (1 << 31);
        state.regs[CTRL_EXT / 4] = state.link_mode;
        state.regs[EEMNGCTL / 4] = 1 << 18;
        if state.firmware_has_phy {
            state.regs[SW_FW_SYNC / 4] = 0x02 << 16;
        }
    }

    pub fn reg(&self, offset: usize) -> u32 {
        self.state.lock().unwrap().regs[offset / 4]
    }

    pub fn set(&self, f: impl FnOnce(&mut State)) {
        f(&mut self.state.lock().unwrap());
    }

    /// Puts `frame` on the wire to the card, with `errors` in its
    /// descriptor's status word: whether the card took it.
    pub fn deliver(&self, frame: &[u8], errors: u32) -> bool {
        self.deliver_to(0, frame, errors)
    }

    /// As [`Card::deliver`], for a frame whose hash is receive queue
    /// `queue`'s.
    pub fn deliver_to(&self, queue: usize, frame: &[u8], status: u32) -> bool {
        let mut state = self.state.lock().unwrap();
        let first = if queue < 4 { RDBAL + 0x100 * queue } else { 0xc000 + 0x40 * queue };
        let at = |register: usize| (first + register - RDBAL) / 4;
        let count = state.regs[at(RDLEN)] as usize / 16;
        let (head, tail) = (state.regs[at(RDH)] as usize, state.regs[at(RDT)] as usize);
        let on = state.regs[at(RXDCTL)] & QUEUE_ENABLE != 0 && state.regs[RCTL / 4] & 2 != 0;
        // RLPML counts the check sequence, and any VLAN tag.
        let long = state.regs[RCTL / 4] & (1 << 5) != 0;
        let longest = if long { state.regs[RLPML / 4] as usize } else { 1522 };
        if !on || !state.link_up || count == 0 || frame.len() + 4 > longest {
            return false;
        }
        assert_eq!(state.regs[at(SRRCTL)] >> 25 & 7, 1, "advanced, one buffer");
        let base = u64::from(state.regs[at(RDBAL)]) | (u64::from(state.regs[at(RDBAL) + 1]) << 32);
        let Some(head) = wire::receive((base, count), head, tail, frame, status) else {
            return false;
        };
        state.regs[at(RDH)] = head as u32;
        if state.regs[GPIE / 4] & (1 << 4) != 0 {
            let (register, byte) =
                if self.variant.apart { (queue, 0) } else { (queue / 2, 2 * (queue % 2)) };
            let entry = state.regs[IVAR0 / 4 + register].to_le_bytes()[byte];
            state.vectors.cause(entry);
        } else {
            state.icr |= 1 << 7;
        }
        true
    }

    fn transmit(state: &mut State) {
        if state.regs[TXDCTL / 4] & QUEUE_ENABLE == 0 || state.regs[TCTL / 4] & 2 == 0 {
            return;
        }
        let count = state.regs[TDLEN / 4] as usize / 16;
        let base = u64::from(state.regs[TDBAL / 4]) | (u64::from(state.regs[TDBAL / 4 + 1]) << 32);
        let (head, tail) = (state.regs[TDH / 4] as usize, state.regs[TDT / 4] as usize);
        state.sender.send(base, count, head, tail);
        state.regs[TDH / 4] = tail as u32;
        if state.regs[GPIE / 4] & (1 << 4) != 0 {
            let entry = state.regs[IVAR0 / 4].to_le_bytes()[1];
            state.vectors.cause(entry);
        } else {
            state.icr |= 1;
        }
    }

    /// Whether the card sends what it is told of, and later what it was.
    pub fn hold(&self, holds: bool) {
        self.set(|state| {
            state.regs[TCTL / 4] = if holds { 0 } else { 2 };
            Card::transmit(state);
        });
    }

    pub fn sent(&self) -> Vec<Vec<u8>> {
        core::mem::take(&mut self.state.lock().unwrap().sender.sent)
    }
}

impl Registers for Card {
    fn read(&self, offset: usize, size: usize) -> u64 {
        assert_eq!(size, 4, "32-bit registers");
        let mut state = self.state.lock().unwrap();
        let value = match offset {
            STATUS if self.variant.fast && state.link_up => (2 << 6) | 0x3 | (1 << 22),
            STATUS => (2 << 6) | if state.link_up { 0x3 } else { 0 },
            EECD => 1 << 9,
            at if at == self.variant.icr => core::mem::take(&mut state.icr),
            // Reading takes software's semaphore.
            SWSM => {
                let value = state.regs[SWSM / 4];
                state.regs[SWSM / 4] |= 1;
                value
            }
            // The counters start again when they are read.
            0x3fa0..0x4100 => core::mem::take(&mut state.regs[offset / 4]),
            _ => state.regs[offset / 4],
        };
        u64::from(value)
    }

    fn write(&self, offset: usize, size: usize, value: u64) {
        assert_eq!(size, 4, "32-bit registers");
        let value = value as u32;
        let reset = self.variant.reset;
        if offset == CTRL && value & reset != 0 {
            self.reset();
            self.state.lock().unwrap().regs[CTRL / 4] = value & !reset;
            return;
        }
        let mut state = self.state.lock().unwrap();
        match offset {
            MDIC => {
                let register = (value >> 16) & 0x1f;
                assert_eq!((value >> 21) & 0x1f, self.variant.phy, "the internal PHY");
                let sync = state.regs[SW_FW_SYNC / 4];
                assert!(
                    sync & 0x02 != 0 && sync & (0x02 << 16) == 0,
                    "MDIO with the PHY's semaphore"
                );
                let data = match (value >> 26) & 3 {
                    2 if register == 0 => state.phy_control,
                    1 if register == 0 => {
                        state.phy_control = value as u16 & !(1 << 9);
                        if value & (1 << 9) != 0 && value & (1 << 12) != 0 {
                            state.negotiations += 1;
                            state.link_up = true;
                        }
                        value as u16
                    }
                    _ => 0,
                };
                state.regs[MDIC / 4] = (value & !0xffff) | u32::from(data) | (1 << 28);
            }
            SW_FW_SYNC => {
                assert_ne!(state.regs[SWSM / 4] & 3, 0, "SW_FW_SYNC with the semaphores");
                let firmware = state.regs[SW_FW_SYNC / 4] & 0xffff_0000;
                state.regs[SW_FW_SYNC / 4] = (value & 0xffff) | firmware;
            }
            EIMS => state.vectors.unmask(value),
            EIMC => state.vectors.unmasked &= !value,
            EIAC => state.vectors.clear = value,
            EIAM => state.vectors.mask = value,
            RXDCTL | TXDCTL if state.queues_stuck => {
                state.regs[offset / 4] = value & !QUEUE_ENABLE;
            }
            at if at == self.variant.imc => state.regs[self.variant.ims / 4] &= !value,
            at if at == self.variant.ims => state.regs[self.variant.ims / 4] |= value,
            0x00c0 | 0x00d0 | 0x00d8 | 0x1500 | 0x1508 | 0x150c => {
                panic!("the other family's interrupt register {offset:#x}")
            }
            TDT => {
                state.regs[TDT / 4] = value;
                Card::transmit(&mut state);
            }
            _ => state.regs[offset / 4] = value,
        }
    }
}

fn start(card: &Arc<Card>, interrupt: Interrupt) -> Result<Running, Error> {
    start_as(card, Mac::I82576, interrupt, &mut |_| false)
}

/// Starts `card` as a `mac`, its lanes given to `give`.
pub fn start_as(
    card: &Arc<Card>,
    mac: Mac,
    interrupt: Interrupt,
    give: &mut dyn FnMut(Lane) -> bool,
) -> Result<Running, Error> {
    let regs = Mmio::fake(card.clone(), SIZE);
    with_resources(give, |resources| igb::start("test", mac, regs, interrupt, FALLBACK, resources))
}

pub fn frame(n: usize) -> Vec<u8> {
    let mut frame = std::vec![0u8; 60 + n % 1400];
    frame[..6].copy_from_slice(&[0xff; 6]);
    frame[6..12].copy_from_slice(&MAC);
    frame[14..22].copy_from_slice(&(n as u64).to_le_bytes());
    frame
}

#[test]
fn an_82576_starts_with_its_queues_on_and_its_link_negotiated() {
    let card = Card::new();
    let igb = start(&card, Interrupt::Msi).unwrap();
    assert_eq!(igb.info().mac, MAC);
    assert_eq!((igb.info().receive_slots, igb.info().transmit_slots), (255, 255));
    assert_eq!(card.reg(SRRCTL), 0x0200_0402, "advanced, one 2 KiB buffer");
    assert_ne!(card.reg(RXDCTL) & QUEUE_ENABLE, 0);
    assert_ne!(card.reg(TXDCTL) & QUEUE_ENABLE, 0);
    assert_eq!(card.reg(RDT), 255);
    assert_ne!(card.reg(CTRL_EXT) & DRV_LOAD, 0, "the firmware told");
    assert_eq!((card.reg(GPIE), card.reg(IVAR0)), (0, 0x8080), "MSI, for queue 0");
    assert_eq!(card.reg(EITR0) & 0x7ffc, 200, "50 us apart");
    assert_ne!(card.reg(IGB.ims) & (1 << 7), 0, "frames received");
    assert_eq!(card.state.lock().unwrap().negotiations, 1);
    assert!(igb.link().up);
    assert_eq!(card.reg(SW_FW_SYNC), 0, "the PHY given back");
    assert_eq!(card.reg(SWSM) & 3, 0, "the semaphores given back");
    assert_eq!(card.state.lock().unwrap().resets, 2, "the card's own and the driver's");
}

#[test]
fn frames_go_both_ways_in_advanced_descriptors() {
    let card = Card::new();
    let mut igb = start(&card, Interrupt::Polled).unwrap();
    assert_eq!(card.reg(IGB.ims), 0, "polled: no interrupts");
    let mut buffer = [0u8; 2048];
    for round in 0..4 {
        for n in 0..200 {
            assert!(igb.send(&frame(round * 1000 + n)));
        }
        assert!(card.sent().is_empty(), "nothing goes before the doorbell");
        igb.flush();
        let sent = card.sent();
        assert_eq!(sent.len(), 200);
        for (n, got) in sent.iter().enumerate() {
            assert_eq!(*got, frame(round * 1000 + n));
        }
        for n in 0..200 {
            assert!(card.deliver(&frame(n), 0), "round {round}, frame {n}");
            let len = igb.receive(&mut buffer).unwrap();
            assert_eq!(&buffer[..len], &frame(n)[..]);
        }
        assert_eq!(igb.receive(&mut buffer), None);
        igb.flush();
    }
    assert_eq!(igb.dropped(), 0);
}

#[test]
fn damaged_frames_are_dropped() {
    let card = Card::new();
    let mut igb = start(&card, Interrupt::Polled).unwrap();
    let mut buffer = [0u8; 2048];
    // An RX data error, then a CRC error, then a good frame.
    assert!(card.deliver(&frame(1), 0x8000_0000));
    assert!(card.deliver(&frame(2), 0x0100_0000));
    assert!(card.deliver(&frame(3), 0));
    let len = igb.receive(&mut buffer).unwrap();
    assert_eq!(&buffer[..len], &frame(3)[..]);
    assert_eq!(igb.dropped(), 2);
}

#[test]
fn a_phy_the_firmware_holds_is_left_alone() {
    let card = Card::new();
    card.set(|state| state.firmware_has_phy = true);
    card.reset();
    let igb = start(&card, Interrupt::Polled).unwrap();
    assert_eq!(card.state.lock().unwrap().negotiations, 0);
    assert_eq!(card.reg(SW_FW_SYNC), 0x02 << 16, "the firmware's, untouched");
    assert_eq!(card.reg(SWSM) & 3, 0);
    assert!(!igb.link().up);
}

#[test]
fn links_other_than_copper_are_refused() {
    let card = Card::new();
    card.set(|state| state.link_mode = 3 << 22);
    assert!(matches!(start(&card, Interrupt::Polled), Err(Error::Unsupported(_))));
}

#[test]
fn queues_that_do_not_turn_on_are_a_timeout() {
    let card = Card::new();
    card.set(|state| state.queues_stuck = true);
    assert!(matches!(start(&card, Interrupt::Polled), Err(Error::Timeout(_))));
    assert_eq!(card.reg(CTRL_EXT) & DRV_LOAD, 0, "given back");
}

#[test]
fn stopping_gives_the_card_back_and_resets_it() {
    let card = Card::new();
    let mut igb = start(&card, Interrupt::Msi).unwrap();
    igb.stop();
    let state = card.state.lock().unwrap();
    assert_eq!(state.resets, 3);
    assert_eq!(state.regs[CTRL_EXT / 4] & DRV_LOAD, 0);
    assert_eq!(state.regs[IGB.ims / 4], 0);
}

#[test]
fn identifies_the_family() {
    assert_eq!(igb::identify(0x10c9), Some(("82576", Mac::I82576)));
    assert_eq!(igb::identify(0x1521), Some(("I350", Mac::I350)));
    assert_eq!(igb::identify(0x1533), Some(("I210", Mac::I210)));
    assert_eq!(igb::identify(0x1539), Some(("I211", Mac::I211)));
    // Fiber and SerDes.
    assert_eq!(igb::identify(0x10e6), None);
    assert_eq!(igb::identify(0x1536), None);
}

/// An 82576 has 24 receive addresses, those past 16 at 0x54e0 (ADR 0944).
#[test]
fn an_82576_takes_23_more_addresses() {
    let card = Card::new();
    let mut igb = start(&card, Interrupt::Polled).unwrap();
    let read = |at| card.reg(at);
    let extra = macs(23);
    assert_eq!(igb.set_receive(Receive::Extra(&extra)).unwrap(), Filtered::Exact);
    for (n, mac) in extra.iter().enumerate().take(15) {
        assert_eq!(entry(read, 0x5400 + 8 * (n + 1)), Some(*mac), "entry {}", n + 1);
    }
    for (n, mac) in extra.iter().enumerate().skip(15) {
        assert_eq!(entry(read, 0x54e0 + 8 * (n - 15)), Some(*mac), "entry {}", n + 1);
    }
    assert_eq!(card.reg(RCTL) & UPE, 0);
    assert_eq!(igb.set_receive(Receive::Extra(&macs(24))).unwrap(), Filtered::Promiscuous);
    assert_ne!(card.reg(RCTL) & UPE, 0);
    assert_eq!(entry(read, 0x54e0), None);
    assert_eq!(igb.set_receive(Receive::Own).unwrap(), Filtered::Exact);
    assert_eq!(card.reg(RCTL) & UPE, 0);
}
