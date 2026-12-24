// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The E610 against the simulated card of [`super::ixgbe`], whose firmware
//! answers admin commands ([`super::beyond`]).

use std::sync::Arc;

use radix_nic::{Error, Jack, Light, Link, Nic};

use super::ixgbe::{Card, start_with};
use super::no_delay;
use crate::ixgbe::{Mac, Port};
use crate::jack::UNANSWERED;
use crate::{Interrupt, Jack as CardJack};

/// The link status's speed bits.
const AT_2500: u32 = 1 << 3;
const AT_10000: u32 = 1 << 5;

fn card(port: Port) -> Arc<Card> {
    Card::new(Mac::E610(port))
}

fn start(card: &Arc<Card>) -> (crate::Card, CardJack) {
    let nic = start_with(card, Interrupt::Polled, &mut |_| false).unwrap();
    let jack = nic.jack().unwrap();
    (nic, jack)
}

fn set(card: &Card, f: impl FnOnce(&mut super::beyond::Aci)) {
    f(&mut card.state.lock().unwrap().beyond.aci);
}

fn module() -> [u8; 256] {
    let mut memory = [0; 256];
    (memory[0], memory[3]) = (3, 0x20);
    memory[20..36].copy_from_slice(b"Some Maker      ");
    memory[40..56].copy_from_slice(b"PART-1          ");
    memory
}

#[test]
fn the_firmware_brings_the_link_up_and_says_how_fast() {
    let card = card(Port::Fixed);
    set(&card, |aci| aci.speed = Some(AT_10000));
    let (mut nic, mut jack) = start(&card);
    assert_eq!(card.state.lock().unwrap().beyond.aci.commands, [0x605, 0x607]);
    assert_eq!(nic.link().mbps, 10_000);
    assert!(jack.tends() && !jack.is_cage());
    assert!(matches!(jack.light(Light::On), Err(Error::Unsupported(_))));
    set(&card, |aci| aci.speed = Some(AT_2500));
    assert_eq!(nic.link().mbps, 10_000, "until it is looked at");
    nic.set_link(jack.tend(&mut no_delay).0.unwrap());
    assert_eq!(nic.link().mbps, 2_500);
    set(&card, |aci| aci.speed = None);
    nic.set_link(jack.tend(&mut no_delay).0.unwrap());
    assert!(!nic.link().up);
}

#[test]
fn each_port_has_a_link_of_its_own() {
    let (one, other) = (card(Port::Fixed), card(Port::Copper2500));
    set(&one, |aci| aci.speed = Some(AT_10000));
    let (first, _) = start(&one);
    let (second, _) = start(&other);
    assert!(first.link().up && !second.link().up);
    assert_eq!(second.fastest(), 2_500);
}

#[test]
fn a_module_is_named_once_and_its_memory_read() {
    let card = card(Port::Cage);
    set(&card, |aci| aci.module = Some(module()));
    let (_nic, mut jack) = start(&card);
    assert!(jack.is_cage());
    let said = std::format!("{}", jack.tend(&mut no_delay).1.unwrap());
    assert_eq!(said, "a 10GBASE-LR module from Some Maker, part PART-1 in its cage");
    assert!(jack.tend(&mut no_delay).1.is_none());
    let mut out = [0; 40];
    assert_eq!(jack.read(0x50, 20, &mut out, &mut no_delay), Ok(true));
    assert_eq!(out, module()[20..60]);
    assert_eq!(jack.read(0x51, 0, &mut out, &mut no_delay), Ok(false), "no second memory");
    set(&card, |aci| aci.module = None);
    assert!(jack.tend(&mut no_delay).1.is_none());
    set(&card, |aci| aci.module = Some(module()));
    assert!(jack.tend(&mut no_delay).1.is_some(), "the same one put back is named again");
}

#[test]
fn a_busy_firmware_is_asked_again() {
    let card = card(Port::Fixed);
    set(&card, |aci| aci.busy = 2);
    let _nic = start(&card);
    assert_eq!(card.state.lock().unwrap().beyond.aci.commands, [0x605, 0x607]);
}

#[test]
fn a_firmware_that_takes_no_commands_fails_the_start() {
    let card = card(Port::Fixed);
    set(&card, |aci| aci.off = true);
    let failed = start_with(&card, Interrupt::Polled, &mut |_| false).err();
    assert!(matches!(failed, Some(Error::Device(_))));
}

#[test]
fn a_port_whose_firmware_stays_silent_has_no_link() {
    let card = card(Port::Fixed);
    set(&card, |aci| aci.speed = Some(AT_10000));
    let (_nic, mut jack) = start(&card);
    let up = jack.tend(&mut no_delay).0;
    assert!(up.unwrap().up);
    set(&card, |aci| aci.off = true);
    for _ in 1..UNANSWERED {
        assert_eq!(jack.tend(&mut no_delay).0, up, "it may be busy");
    }
    for _ in 0..3 {
        assert_eq!(jack.tend(&mut no_delay).0, Some(Link::default()));
    }
    set(&card, |aci| aci.off = false);
    assert_eq!(jack.tend(&mut no_delay).0, up);
}
