// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The ixgbe driver against a simulated X540 or 82599: the extended
//! interrupt registers, queue 0 at 0x1000 and 0x6000, a receiver and a
//! transmitter that RXCTRL and DMATXCTL turn on, and the link in LINKS.
//! The X540's reset must be made with the PHY's semaphore held; the
//! 82599's link comes up once it is negotiated again. An X552 or X553 has
//! its internal PHY behind the sideband, its MDIO bus and its firmware's
//! commands ([`Beyond`]).

use std::sync::{Arc, Mutex};
use std::vec::Vec;

use radix_hw::{Mmio, Registers};
use radix_nic::{Error, Filtered, Nic, Receive};

use super::beyond::Beyond;
use super::i2c::Wires;
use super::wire::{self, Sender, Vectors};
use super::{entry, macs, with_resources, write_mem};
use crate::Card as Running;
use crate::ixgbe::{self, Mac, Phy, Port};
use crate::{Interrupt, Lane};

const MAC: [u8; 6] = [0xa0, 0x36, 0x9f, 0x01, 0x02, 0x03];

const CTRL: usize = 0x0_0000;
const STATUS: usize = 0x0_0008;
const CTRL_EXT: usize = 0x0_0018;
const EICR: usize = 0x0_0800;
const EITR0: usize = 0x0_0820;
const EIMS: usize = 0x0_0880;
const EIMC: usize = 0x0_0888;
const GPIE: usize = 0x0_0898;
const IVAR0: usize = 0x0_0900;
const EIAC: usize = 0x0_0810;
const EIMS_EX: usize = 0x0_0aa0;
const EIAM_EX: usize = 0x0_0ad0;
const RDBAL: usize = 0x0_1000;
const RDLEN: usize = 0x0_1008;
const RDH: usize = 0x0_1010;
const RDT: usize = 0x0_1018;
const RXDCTL: usize = 0x0_1028;
const SRRCTL: usize = 0x0_2100;
const RDRXCTL: usize = 0x0_2f00;
const RXCTRL: usize = 0x0_3000;
const RXPBSIZE0: usize = 0x0_3c00;
const HLREG0: usize = 0x0_4240;
pub const MAXFRS: usize = 0x0_4268;
pub const AUTOC: usize = 0x0_42a0;
const LINKS: usize = 0x0_42a4;
const AUTOC2: usize = 0x0_42a8;
const DMATXCTL: usize = 0x0_4a80;
const FCTRL: usize = 0x0_5080;
const RAL0: usize = 0x0_5400;
const RAH0: usize = 0x0_5404;
const TDBAL: usize = 0x0_6000;
const TDLEN: usize = 0x0_6008;
const TDH: usize = 0x0_6010;
const TDT: usize = 0x0_6018;
const TXDCTL: usize = 0x0_6028;
pub const SECRXCTRL: usize = 0x0_8d00;
const SECRXSTAT: usize = 0x0_8d04;
const MPSAR_LO0: usize = 0x0_a600;
const SWSM: usize = 0x1_0140;
const SW_FW_SYNC: usize = 0x1_0160;
const X553_SWSM: usize = 0x1_5f70;
const X553_SW_FW_SYNC: usize = 0x1_5f78;
const I2CCTL_X550: usize = 0x1_5f5c;
const I2CCTL: usize = 0x0_0028;
pub const ESDP: usize = 0x0_0020;
const ANLP1: usize = 0x0_42b0;
const EERD: usize = 0x1_0014;
const CORECTL: usize = 0x1_4f00;
pub const NW_MNG_IF_SEL: usize = 0x1_1178;
const SIZE: usize = 0x9_0000;

const RST: u32 = 1 << 26;
const LNK_RST: u32 = 1 << 3;
const QUEUE_ENABLE: u32 = 1 << 25;
const DRV_LOAD: u32 = 1 << 28;
const REGSMP: u32 = 1 << 31;

pub struct State {
    pub regs: Vec<u32>,
    /// The two wires to the cage, on an 82599.
    pub wires: Wires,
    /// What an X550EM has besides the MAC.
    pub beyond: Beyond,
    /// The NVM's words, zero where it has none.
    pub nvm: Vec<u16>,
    /// What was written to CORECTL.
    pub corectl: Vec<u32>,
    /// The link mode the other end is in, if it takes only one.
    pub partner: Option<u32>,
    pub port: u32,
    eicr: u32,
    pub mac: Mac,
    pub link_up: bool,
    /// LINKS's speed bits, once up.
    speed: u32,
    /// Its CTRL reset bits, as written at each reset.
    resets: Vec<u32>,
    /// Whether its reset, once made, never clears.
    reset_stuck: bool,
    queues_stuck: bool,
    pub negotiations: u32,
    pub sender: Sender,
    pub vectors: Vectors,
}

impl State {
    /// Where the card's semaphores are: SWSM and SW_FW_SYNC.
    fn semaphores(&self) -> (usize, usize) {
        if matches!(self.mac, Mac::X553(_)) {
            (X553_SWSM, X553_SW_FW_SYNC)
        } else {
            (SWSM, SW_FW_SYNC)
        }
    }

    /// What the driver holds in SW_FW_SYNC.
    fn held(&self) -> u32 {
        self.regs[self.semaphores().1 / 4]
    }
}

pub struct Card {
    pub state: Mutex<State>,
}

impl Card {
    pub fn new(mac: Mac) -> Arc<Card> {
        let state = State {
            regs: std::vec![0; SIZE / 4],
            wires: Wires::default(),
            beyond: Beyond::default(),
            nvm: std::vec![0; 0x400],
            corectl: Vec::new(),
            partner: None,
            port: 0,
            eicr: 0,
            mac,
            link_up: !matches!(mac, Mac::I82599 | Mac::I82599Kx4),
            speed: 3 << 28,
            resets: Vec::new(),
            reset_stuck: false,
            queues_stuck: false,
            negotiations: 0,
            sender: Sender::saying_context(),
            vectors: Vectors::default(),
        };
        let card = Arc::new(Card { state: Mutex::new(state) });
        card.set(|state| state.wires.x550 = matches!(state.mac, Mac::X552(_) | Mac::X553(_)));
        Card::load(&mut card.state.lock().unwrap());
        card
    }

    /// What a reset leaves: the registers as they start, the address
    /// loaded from the NVM, and the 82599's link kept down by AUTOC2.
    fn load(state: &mut State) {
        // The board's straps are not the MAC's to reset.
        let straps = state.regs[NW_MNG_IF_SEL / 4];
        state.regs.iter_mut().for_each(|r| *r = 0);
        state.regs[NW_MNG_IF_SEL / 4] = straps;
        state.vectors = Vectors::default();
        state.regs[RAL0 / 4] = u32::from_le_bytes([MAC[0], MAC[1], MAC[2], MAC[3]]);
        state.regs[RAH0 / 4] = u32::from(u16::from_le_bytes([MAC[4], MAC[5]])) | (1 << 31);
        state.regs[HLREG0 / 4] = 0x2fff;
        if matches!(state.mac, Mac::I82599 | Mac::I82599Kx4) {
            state.regs[AUTOC2 / 4] = 0x7 << 28;
            // 10 Gb/s serial, as an SFP+ card's NVM has it.
            state.regs[AUTOC / 4] = 3 << 13;
        }
    }

    pub fn set_reg(&self, offset: usize, value: u32) {
        self.set(|state| state.regs[offset / 4] = value);
    }

    pub fn reg(&self, offset: usize) -> u32 {
        self.state.lock().unwrap().regs[offset / 4]
    }

    fn set(&self, f: impl FnOnce(&mut State)) {
        f(&mut self.state.lock().unwrap());
    }

    fn deliver(&self, frame: &[u8], errors: u32) -> bool {
        self.deliver_to(0, frame, errors)
    }

    /// Puts `frame`, whose hash is receive queue `queue`'s, on the wire to
    /// the card, with `status` in its descriptor: whether the card took it.
    pub fn deliver_to(&self, queue: usize, frame: &[u8], status: u32) -> bool {
        let mut state = self.state.lock().unwrap();
        let at = |register: usize| (register + 0x40 * queue) / 4;
        let count = state.regs[at(RDLEN)] as usize / 16;
        let (head, tail) = (state.regs[at(RDH)] as usize, state.regs[at(RDT)] as usize);
        let on = state.regs[at(RXDCTL)] & QUEUE_ENABLE != 0 && state.regs[RXCTRL / 4] & 1 != 0;
        // MAXFRS counts the check sequence, but no VLAN tag.
        let long = state.regs[HLREG0 / 4] & (1 << 2) != 0;
        let longest = if long { state.regs[MAXFRS / 4] as usize >> 16 } else { 1518 };
        let tag = if frame[12..14] == [0x81, 0] { 4 } else { 0 };
        if !on || !state.link_up || count == 0 || frame.len() + 4 - tag > longest {
            return false;
        }
        assert_eq!(state.regs[SRRCTL / 4 + queue] >> 25 & 7, 1, "advanced, one buffer");
        let base = u64::from(state.regs[at(RDBAL)]) | (u64::from(state.regs[at(RDBAL) + 1]) << 32);
        let Some(head) = wire::receive((base, count), head, tail, frame, status) else {
            return false;
        };
        state.regs[at(RDH)] = head as u32;
        if state.regs[GPIE / 4] & (1 << 4) != 0 {
            let entry = state.regs[IVAR0 / 4 + queue / 2].to_le_bytes()[2 * (queue % 2)];
            state.vectors.cause(entry);
        } else {
            state.eicr |= 1;
        }
        true
    }

    fn transmit(state: &mut State) {
        if state.regs[TXDCTL / 4] & QUEUE_ENABLE == 0 || state.regs[DMATXCTL / 4] & 1 == 0 {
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
            state.eicr |= 1;
        }
    }

    /// Whether the card keeps what it is told to send, and later sends it.
    pub fn hold(&self, holds: bool) {
        self.set(|state| {
            state.regs[DMATXCTL / 4] = u32::from(!holds);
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
            // Bus mastering stops once it is disabled.
            STATUS => {
                let master = if state.regs[CTRL / 4] & (1 << 2) != 0 { 0 } else { 1 << 19 };
                master | (state.port << 2)
            }
            I2CCTL | I2CCTL_X550 => state.wires.read(),
            ANLP1 => 1 << 16,
            CTRL if state.reset_stuck && !state.resets.is_empty() => state.regs[CTRL / 4] | RST,
            EICR => core::mem::take(&mut state.eicr),
            LINKS => {
                if state.link_up {
                    (1 << 30) | state.speed
                } else {
                    0
                }
            }
            SECRXSTAT => 1,
            // Reading takes the semaphore when it is free.
            SWSM | SW_FW_SYNC | X553_SWSM | X553_SW_FW_SYNC => {
                let at = state.semaphores();
                assert!(offset == at.0 || offset == at.1, "the other semaphores, {offset:#x}");
                let bit = if offset == at.0 { 1 } else { REGSMP };
                let value = state.regs[offset / 4];
                state.regs[offset / 4] |= bit;
                value
            }
            // The counters start again when they are read.
            0x3fa0..0x4100 | 0x1430 => core::mem::take(&mut state.regs[offset / 4]),
            _ => match state.beyond.read(offset) {
                Some(value) => value,
                None => state.regs[offset / 4],
            },
        };
        u64::from(value)
    }

    fn write(&self, offset: usize, size: usize, value: u64) {
        assert_eq!(size, 4, "32-bit registers");
        let value = value as u32;
        let mut state = self.state.lock().unwrap();
        match offset {
            CTRL if value & (RST | LNK_RST) != 0 => {
                if !matches!(state.mac, Mac::I82599 | Mac::I82599Kx4) {
                    let sync = state.regs[state.semaphores().1 / 4];
                    assert_ne!(
                        sync & (0x02 << state.port),
                        0,
                        "the reset with the PHY's semaphore held"
                    );
                }
                state.resets.push(value & (RST | LNK_RST));
                let (swsm_at, sync_at) = state.semaphores();
                let sync = state.regs[sync_at / 4];
                let swsm = state.regs[swsm_at / 4];
                Card::load(&mut state);
                // The semaphores are not the MAC's to reset.
                state.regs[sync_at / 4] = sync;
                state.regs[swsm_at / 4] = swsm;
                if value & LNK_RST != 0 {
                    state.link_up = false;
                }
                state.regs[CTRL / 4] = value & !(RST | LNK_RST);
            }
            AUTOC if value & (1 << 12) != 0 => {
                assert_eq!(state.regs[AUTOC2 / 4] & (0x7 << 28), 0, "the link allowed up");
                state.negotiations += 1;
                state.link_up = state.partner.is_none_or(|mode| value & (7 << 13) == mode);
                state.regs[AUTOC / 4] = value & !(1 << 12);
            }
            SW_FW_SYNC | X553_SW_FW_SYNC => {
                let (swsm, sync) = state.semaphores();
                assert_eq!(offset, sync, "the other semaphores");
                assert!(
                    state.regs[swsm / 4] & 1 != 0 && state.regs[sync / 4] & REGSMP != 0,
                    "SW_FW_SYNC with both semaphores held"
                );
                state.regs[offset / 4] = value;
            }
            I2CCTL => {
                let phy = 0x02 << state.port;
                assert_ne!(state.regs[SW_FW_SYNC / 4] & phy, 0, "the wires with the PHY held");
                state.wires.write(value);
            }
            I2CCTL_X550 => {
                let held = state.held();
                assert_eq!(held & 0x1806, 0x1806, "the shared wires held");
                // Port 1 of an X552 is behind a multiplexer.
                if state.port == 1 && matches!(state.mac, Mac::X552(_)) {
                    assert_ne!(state.regs[ESDP / 4] & 2, 0, "switched to port 1");
                }
                state.wires.write(value);
            }
            EERD => {
                let word = state.nvm[(value >> 2) as usize];
                state.regs[EERD / 4] = (u32::from(word) << 16) | 2;
            }
            CORECTL => state.corectl.push(value),
            RXDCTL | TXDCTL if state.queues_stuck => state.regs[offset / 4] = value & !QUEUE_ENABLE,
            EIMS_EX => state.vectors.unmask(value),
            EIAC => state.vectors.clear = value,
            EIAM_EX => state.vectors.mask = value,
            EIMC => state.regs[EIMS / 4] &= !value,
            EIMS => state.regs[EIMS / 4] |= value,
            0x00c0 | 0x00d0 | 0x00d8 | 0x0100 | 0x0400 | 0x2800 | 0x3800 => {
                panic!("an e1000 register, {offset:#x}")
            }
            TDT => {
                state.regs[TDT / 4] = value;
                Card::transmit(&mut state);
            }
            _ => {
                let held = state.held();
                let State { beyond, nvm, .. } = &mut *state;
                if !beyond.write(offset, value, held, nvm) {
                    state.regs[offset / 4] = value;
                }
            }
        }
    }
}

fn start(card: &Arc<Card>, interrupt: Interrupt) -> Result<Running, Error> {
    start_with(card, interrupt, &mut |_| false)
}

/// Starts `card`, its lanes given to `give`.
pub fn start_with(
    card: &Arc<Card>,
    interrupt: Interrupt,
    give: &mut dyn FnMut(Lane) -> bool,
) -> Result<Running, Error> {
    let regs = Mmio::fake(card.clone(), SIZE);
    let mac = card.state.lock().unwrap().mac;
    with_resources(give, |resources| {
        ixgbe::start("test", mac, regs, interrupt, [0x02, 0, 0, 0, 0, 1], resources)
    })
}

fn frame(n: usize) -> Vec<u8> {
    let mut frame = std::vec![0u8; 60 + n % 1400];
    frame[..6].copy_from_slice(&[0xff; 6]);
    frame[6..12].copy_from_slice(&MAC);
    frame[14..22].copy_from_slice(&(n as u64).to_le_bytes());
    frame
}

#[test]
fn an_x540_starts_at_10_gigabits() {
    let card = Card::new(Mac::X540);
    let nic = start(&card, Interrupt::Msi).unwrap();
    assert_eq!(nic.info().mac, MAC);
    assert_eq!((nic.info().receive_slots, nic.info().transmit_slots), (511, 511));
    assert_eq!(card.state.lock().unwrap().resets, [RST], "the MAC's reset");
    assert_eq!(card.reg(SW_FW_SYNC), 0, "the PHY and the register given back");
    assert_eq!(card.reg(SWSM), 0);
    assert_ne!(card.reg(CTRL_EXT) & DRV_LOAD, 0, "the firmware told");
    assert_eq!(card.reg(RXPBSIZE0), 384 << 10);
    assert_eq!(card.reg(SRRCTL), 0x0200_0402, "advanced, one 2 KiB buffer");
    assert_eq!(
        card.reg(HLREG0) & 0x407,
        0x407,
        "CRC added, stripped, frames padded, as long as MAXFRS says"
    );
    assert_ne!(card.reg(RDRXCTL) & 2, 0, "CRC stripped");
    assert_eq!(card.reg(FCTRL), (1 << 10) | (1 << 8), "broadcasts, every multicast");
    assert_eq!(card.reg(MPSAR_LO0), 1, "pool 0");
    assert_eq!(card.reg(DMATXCTL) & 1, 1);
    assert_eq!(card.reg(RXCTRL) & 1, 1);
    assert_eq!(card.reg(SECRXCTRL), 0, "the receive path let go");
    assert_eq!(card.reg(RDT), 511);
    assert_eq!((card.reg(GPIE), card.reg(IVAR0)), (0, 0x8080), "MSI, for queue 0");
    assert_eq!(card.reg(EITR0) & 0xff8, 200, "50 us apart");
    assert_eq!(card.reg(EIMS), 1 | (1 << 20), "queue 0 and the link");
    let link = nic.link();
    assert!(link.up && link.full_duplex);
    assert_eq!(link.mbps, 10_000);
}

#[test]
fn an_82599_resets_its_link_and_negotiates_it_again() {
    let card = Card::new(Mac::I82599);
    let nic = start(&card, Interrupt::Polled).unwrap();
    let state = card.state.lock().unwrap();
    assert_eq!(state.resets, [LNK_RST], "the link down: the link reset too");
    assert_eq!(state.negotiations, 1);
    assert_eq!(state.regs[AUTOC2 / 4] & (0x7 << 28), 0, "the link let up");
    assert_eq!(state.regs[EIMS / 4], 0, "polled: no interrupts");
    drop(state);
    assert!(nic.link().up);
}

#[test]
fn an_x550_says_its_other_speeds() {
    let card = Card::new(Mac::X550);
    let nic = start(&card, Interrupt::Polled).unwrap();
    card.set(|state| state.speed = (2 << 28) | (1 << 27));
    assert_eq!(nic.link().mbps, 2_500);
    card.set(|state| state.speed = (1 << 28) | (1 << 27));
    assert_eq!(nic.link().mbps, 5_000);
    card.set(|state| state.speed = 2 << 28);
    assert_eq!(nic.link().mbps, 1_000);
    card.set(|state| state.link_up = false);
    assert_eq!(nic.link(), radix_nic::Link::default());
}

#[test]
fn frames_go_both_ways_round_the_rings() {
    let card = Card::new(Mac::X540);
    let mut nic = start(&card, Interrupt::Msi).unwrap();
    let mut buffer = [0u8; 2048];
    for n in 0..600 {
        assert!(nic.send(&frame(n)));
        nic.flush();
        assert_eq!(card.sent(), [frame(n)]);
        assert!(card.deliver(&frame(n), 0), "frame {n}");
        let len = nic.receive(&mut buffer).unwrap();
        assert_eq!(&buffer[..len], &frame(n)[..]);
        assert_eq!(nic.receive(&mut buffer), None);
        assert_eq!(card.state.lock().unwrap().eicr, 0, "acknowledged");
        nic.flush();
    }
    assert_eq!(nic.dropped(), 0);
}

#[test]
fn damaged_frames_are_dropped() {
    let card = Card::new(Mac::X540);
    let mut nic = start(&card, Interrupt::Polled).unwrap();
    let mut buffer = [0u8; 2048];
    // Any MAC error, then a CRC error, then a good frame.
    assert!(card.deliver(&frame(1), 0x2000_0000));
    assert!(card.deliver(&frame(2), 0x0100_0000));
    assert!(card.deliver(&frame(3), 0));
    let len = nic.receive(&mut buffer).unwrap();
    assert_eq!(&buffer[..len], &frame(3)[..]);
    assert_eq!(nic.dropped(), 2);
}

/// What the card did not write of a frame is never handed on: it would be
/// what the buffer held before.
#[test]
fn frames_in_pieces_that_do_not_fit_their_slots_are_dropped() {
    let card = Card::new(Mac::X540);
    let mut nic = start(&card, Interrupt::Polled).unwrap();
    let ring = u64::from(card.reg(RDBAL)) | (u64::from(card.reg(RDBAL + 4)) << 32);
    // The first says that it is longer than its slot; the second goes on in
    // the third, though it does not fill its own.
    for n in 1..=4 {
        assert!(card.deliver(&frame(n), 0));
    }
    write_mem(ring + 12, &9_000u16.to_le_bytes());
    write_mem(ring + 16 + 8, &[0x01, 0, 0, 0]);
    let mut buffer = [0xee; 9_728];
    let len = nic.receive(&mut buffer).unwrap();
    assert_eq!(&buffer[..len], &frame(4)[..]);
    assert!(buffer[len..].iter().all(|byte| *byte == 0xee));
    assert_eq!(nic.dropped(), 2);
}

#[test]
fn a_reset_that_never_finishes_is_a_timeout() {
    let card = Card::new(Mac::X540);
    card.set(|state| state.reset_stuck = true);
    assert_eq!(start(&card, Interrupt::Polled).err(), Some(Error::Timeout("resetting")));
}

#[test]
fn queues_that_do_not_turn_on_are_a_timeout() {
    let card = Card::new(Mac::X540);
    card.set(|state| state.queues_stuck = true);
    assert!(matches!(start(&card, Interrupt::Polled), Err(Error::Timeout(_))));
    assert_eq!(card.reg(CTRL_EXT) & DRV_LOAD, 0, "given back");
}

#[test]
fn stopping_gives_the_card_back_and_resets_it() {
    let card = Card::new(Mac::X540);
    let mut nic = start(&card, Interrupt::Msi).unwrap();
    nic.stop();
    nic.stop();
    let state = card.state.lock().unwrap();
    assert_eq!(state.resets.len(), 2);
    assert_eq!(state.regs[CTRL_EXT / 4] & DRV_LOAD, 0);
    assert_eq!(state.regs[EIMS / 4], 0);
}

#[test]
fn identifies_the_family() {
    assert_eq!(ixgbe::identify(0x10fb), Some(("82599ES", Mac::I82599)));
    assert_eq!(ixgbe::identify(0x1528), Some(("X540-T2", Mac::X540)));
    assert_eq!(ixgbe::identify(0x15d1), Some(("X550-T1", Mac::X550)));
    assert_eq!(ixgbe::identify(0x15ad), Some(("X552 10GBASE-T", Mac::X552(Phy::X557))));
    assert_eq!(ixgbe::identify(0x15e5), Some(("X553 1000BASE-T", Mac::X553(Phy::Firmware))));
    assert_eq!(ixgbe::identify(0x57af), Some(("E610 SFP+", Mac::E610(Port::Cage))));
    // The 82598, and the X550EM's XFI and QSFP, which no known board has.
    for device in [0x10c6, 0x15b0, 0x15ca, 0x15cc] {
        assert_eq!(ixgbe::identify(device), None, "{device:#06x}");
    }
}

/// An 82599 has 128 receive addresses, those past 16 at 0xa200, each in
/// pool 0; past them FCTRL.UPE takes every unicast frame (ADR 0944).
#[test]
fn an_82599_takes_127_more_addresses_in_pool_0() {
    let card = Card::new(Mac::I82599);
    let mut ix = start(&card, Interrupt::Polled).unwrap();
    let read = |at| card.reg(at);
    let extra = macs(127);
    assert_eq!(ix.set_receive(Receive::Extra(&extra)).unwrap(), Filtered::Exact);
    assert_eq!(entry(read, 0x5400 + 8), Some(extra[0]));
    assert_eq!(entry(read, 0xa200 + 8 * 16), Some(extra[15]));
    assert_eq!(entry(read, 0xa200 + 8 * 127), Some(extra[126]));
    assert_eq!(card.reg(0xa600 + 8 * 127), 1, "in pool 0");
    assert_eq!(card.reg(FCTRL) & (1 << 9), 0);
    assert_eq!(ix.set_receive(Receive::Extra(&macs(128))).unwrap(), Filtered::Promiscuous);
    assert_ne!(card.reg(FCTRL) & (1 << 9), 0);
    assert_ne!(card.reg(FCTRL) & (1 << 10), 0, "broadcasts still taken");
    assert_eq!(entry(read, 0xa200 + 8 * 16), None);
    assert_eq!(card.reg(0xa600 + 8 * 16), 0);
    assert_eq!(ix.set_receive(Receive::Own).unwrap(), Filtered::Exact);
    assert_eq!(card.reg(FCTRL) & (1 << 9), 0);
}
