// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An 82599's cage with a module on its two wires ([`super::i2c`]), against
//! the simulated card of [`super::ixgbe`].

use std::sync::Arc;

use radix_nic::{Error, Jack, Nic};

use super::ixgbe::{AUTOC, Card, ESDP, start_with};
use super::no_delay;
use crate::ixgbe::Mac;
use crate::{Interrupt, Jack as CardJack};

const SDP1: u32 = 1 << 1;
const SDP3: u32 = 1 << 3;
const SDP5: u32 = 1 << 5;
const LMS: u32 = 7 << 13;
const ONE_GIGABIT: u32 = 2 << 13;
const TEN_GIGABIT: u32 = 3 << 13;

/// A module's memory, with its compliance bytes for 10 and 1 Gb/s and its
/// cable's.
fn module(ten: u8, one: u8, cable: u8) -> [u8; 256] {
    let mut memory = [0; 256];
    (memory[0], memory[3], memory[6], memory[8]) = (3, ten, one, cable);
    memory[20..36].copy_from_slice(b"Some Maker      ");
    memory[40..56].copy_from_slice(b"PART-1          ");
    memory[0x3c] = 4;
    memory
}

fn sr() -> [u8; 256] {
    module(0x10, 0, 0)
}

/// An 82599 whose NVM has a sequence of two words for each of the four kinds
/// the list names, the words saying which.
fn card() -> Arc<Card> {
    let card = Card::new(Mac::I82599);
    let mut state = card.state.lock().unwrap();
    state.nvm[0x2b] = 0x100;
    for (entry, id) in (3..=6u16).enumerate() {
        let data = 0x200 + 0x10 * id;
        let at = 0x101 + 2 * entry;
        (state.nvm[at], state.nvm[at + 1]) = (id, data);
        let at = usize::from(data);
        state.nvm[at + 1..at + 4].copy_from_slice(&[id << 8 | 1, id << 8 | 2, 0xffff]);
    }
    state.nvm[0x109] = 0xffff;
    drop(state);
    card
}

fn start(card: &Arc<Card>) -> (crate::Card, CardJack) {
    let nic = start_with(card, Interrupt::Polled, &mut |_| false).unwrap();
    let jack = nic.jack().unwrap();
    (nic, jack)
}

fn put_in(card: &Card, memory: Option<&[u8; 256]>) {
    card.state.lock().unwrap().wires.module = memory.copied();
}

fn tend(jack: &mut CardJack) -> Option<std::string::String> {
    jack.tend(&mut no_delay).1.map(|module| std::format!("{module}"))
}

#[test]
fn a_module_at_the_start_is_set_up_and_told_once() {
    let card = card();
    put_in(&card, Some(&sr()));
    let (nic, mut jack) = start(&card);
    assert!(jack.is_cage());
    assert_eq!(card.state.lock().unwrap().corectl, [0x501, 0x502], "optics, port 0");
    assert_eq!(card.reg(AUTOC) & LMS, TEN_GIGABIT);
    assert_eq!(card.reg(ESDP) & (SDP3 | SDP5), SDP5, "laser on, 10 Gb/s selected");
    assert!(nic.link().up);
    assert_eq!(
        tend(&mut jack).as_deref(),
        Some("a 10GBASE-SR module from Some Maker, part PART-1 in its cage")
    );
    assert_eq!(tend(&mut jack), None);
}

#[test]
fn each_kind_and_port_has_its_sequence_and_speed() {
    for (port, memory, words, mode, name) in [
        (1, module(0, 0, 4), 0x401, TEN_GIGABIT, "passive direct-attach cable"),
        (0, module(0, 0, 8), 0x501, TEN_GIGABIT, "limiting active direct-attach cable"),
        (1, module(0x20, 0, 0), 0x601, TEN_GIGABIT, "10GBASE-LR"),
        (0, module(0, 8, 0), 0x501, ONE_GIGABIT, "1000BASE-T"),
        (1, module(0, 1, 0), 0x601, ONE_GIGABIT, "1000BASE-SX"),
        (0, module(0, 0, 0), 0x501, TEN_GIGABIT, "unnamed kind of"),
    ] {
        let card = card();
        card.state.lock().unwrap().port = port;
        put_in(&card, Some(&memory));
        let (_nic, mut jack) = start(&card);
        assert_eq!(card.state.lock().unwrap().corectl[0], words, "{name}");
        assert_eq!(card.reg(AUTOC) & LMS, mode, "{name}");
        assert_eq!(card.reg(ESDP) & SDP5 != 0, mode == TEN_GIGABIT, "{name}");
        assert!(tend(&mut jack).unwrap().contains(name), "{name}");
    }
}

#[test]
fn a_module_put_in_later_is_found_and_one_taken_out_forgotten() {
    let card = card();
    let (_nic, mut jack) = start(&card);
    {
        let mut state = card.state.lock().unwrap();
        assert!(state.corectl.is_empty());
        assert_eq!(state.negotiations, 1, "as the NVM has it");
        state.link_up = false;
        state.partner = Some(ONE_GIGABIT);
    }
    assert_eq!(tend(&mut jack), None);
    put_in(&card, Some(&module(0, 8, 0)));
    assert!(tend(&mut jack).unwrap().contains("1000BASE-T"));
    assert!(card.state.lock().unwrap().link_up);
    // Out and in again, with the link down meanwhile.
    put_in(&card, None);
    card.state.lock().unwrap().link_up = false;
    assert_eq!(tend(&mut jack), None);
    put_in(&card, Some(&module(0, 8, 0)));
    assert!(tend(&mut jack).is_some(), "told again");
}

#[test]
fn a_module_of_both_speeds_finds_the_other_end_at_1_gigabit() {
    let card = card();
    card.state.lock().unwrap().partner = Some(ONE_GIGABIT);
    put_in(&card, Some(&module(0x10, 1, 0)));
    let (nic, mut jack) = start(&card);
    assert!(!nic.link().up, "10 Gb/s first");
    assert!(tend(&mut jack).is_some());
    assert_eq!(card.reg(AUTOC) & LMS, TEN_GIGABIT, "telling waits for nothing");
    assert_eq!(tend(&mut jack), None);
    assert!(nic.link().up);
    assert_eq!((card.reg(AUTOC) & LMS, card.reg(ESDP) & SDP5), (ONE_GIGABIT, 0));
}

#[test]
fn the_speeds_are_tried_again_when_the_signal_changes_and_now_and_then() {
    let card = card();
    card.state.lock().unwrap().partner = Some(7 << 13);
    put_in(&card, Some(&module(0x10, 1, 0)));
    let (_nic, mut jack) = start(&card);
    assert!(tend(&mut jack).is_some());
    let tried = |jack: &mut CardJack| {
        let before = card.state.lock().unwrap().negotiations;
        assert_eq!(tend(jack), None);
        card.state.lock().unwrap().negotiations != before
    };
    assert!(tried(&mut jack), "once for the new module");
    assert_eq!(card.reg(AUTOC) & LMS, TEN_GIGABIT, "left at 10 Gb/s");
    assert!(!tried(&mut jack));
    card.state.lock().unwrap().regs[ESDP / 4] ^= SDP1;
    assert!(tried(&mut jack), "a signal");
    for look in 1..10 {
        assert!(!tried(&mut jack), "look {look}");
    }
    assert!(tried(&mut jack), "after ten");
    // A link that is up is left alone.
    card.state.lock().unwrap().link_up = true;
    card.state.lock().unwrap().regs[ESDP / 4] ^= SDP1;
    assert!(!tried(&mut jack));
}

#[test]
fn the_memory_is_read_over_the_wires_in_short_blocks() {
    let card = card();
    let mut memory = sr();
    for (n, byte) in memory.iter_mut().enumerate().skip(60) {
        *byte = n as u8;
    }
    put_in(&card, Some(&memory));
    let (_nic, mut jack) = start(&card);
    // A module that takes its time is waited for.
    card.state.lock().unwrap().wires.stretch = 100;
    let mut out = [0; 196];
    assert_eq!(jack.read(0x50, 60, &mut out, &mut no_delay), Ok(true));
    assert_eq!(out, memory[60..]);
    assert_eq!(card.state.lock().unwrap().wires.longest, 16);
    // Nothing at the second address, a clock held for good, and no module.
    assert_eq!(jack.read(0x51, 0, &mut out[..8], &mut no_delay), Ok(false));
    card.state.lock().unwrap().wires.stretch = u32::MAX;
    assert_eq!(jack.read(0x50, 0, &mut out[..8], &mut no_delay), Ok(false));
    card.state.lock().unwrap().wires.stretch = 0;
    assert_eq!(jack.read(0x50, 0, &mut out[..8], &mut no_delay), Ok(true), "it recovers");
    put_in(&card, None);
    assert_eq!(jack.read(0x50, 0, &mut out[..8], &mut no_delay), Ok(false));
}

#[test]
fn a_firmware_that_keeps_the_wires_is_a_timeout() {
    let card = card();
    let (_nic, mut jack) = start(&card);
    // The firmware's bit for port 0's PHY.
    card.state.lock().unwrap().regs[0x1_0160 / 4] = 0x02 << 5;
    let err = jack.read(0x50, 0, &mut [0], &mut no_delay);
    assert!(matches!(err, Err(Error::Timeout(_))), "{err:?}");
}

#[test]
fn an_nvm_without_a_sequence_is_said_and_the_link_set_all_the_same() {
    let card = Card::new(Mac::I82599);
    put_in(&card, Some(&module(0, 8, 0)));
    let (_nic, mut jack) = start(&card);
    assert_eq!(card.reg(AUTOC) & LMS, ONE_GIGABIT);
    assert!(tend(&mut jack).unwrap().ends_with("; the card's NVM has no sequence for it"));
}

#[test]
fn only_an_82599_with_cages_has_one() {
    for mac in [Mac::X540, Mac::I82599Kx4] {
        let card = Card::new(mac);
        let (_nic, mut jack) = start(&card);
        assert!(!jack.is_cage(), "{mac:?}");
        assert!(jack.read(0x50, 0, &mut [0], &mut no_delay).is_err());
        assert_eq!(tend(&mut jack), None);
    }
}
