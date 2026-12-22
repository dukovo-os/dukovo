// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The X552 and X553 against the simulated card of [`super::ixgbe`]: what
//! each kind of port is set up with beyond the MAC.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::vec::Vec;

use radix_nic::{Error, Jack, Nic};

use super::ixgbe::{Card, ESDP, NW_MNG_IF_SEL, SECRXCTRL, start_with};
use super::no_delay;
use crate::ixgbe::{Mac, Phy};
use crate::{Interrupt, Jack as CardJack};

/// The internal PHY's registers of port 0.
const LINK_CTRL_1: u32 = 0x420c;
const ST20: u32 = 0x5054;
const SGMII_CTRL: u32 = 0x42a0;
const HLREG0: usize = 0x0_4240;

fn start(card: &Arc<Card>) -> (crate::Card, CardJack) {
    let nic = start_with(card, Interrupt::Polled, &mut |_| false).unwrap();
    let jack = nic.jack().unwrap();
    (nic, jack)
}

fn card(mac: Mac, port: u32) -> Arc<Card> {
    let card = Card::new(mac);
    card.state.lock().unwrap().port = port;
    card
}

fn kr(card: &Card, register: u32) -> u32 {
    let state = card.state.lock().unwrap();
    let register = register + 0x4000 * state.port;
    state.beyond.kr.get(&register).copied().unwrap_or(0)
}

fn mdio(card: &Card, phy: u32, device: u32, register: u32) -> Option<u16> {
    card.state.lock().unwrap().beyond.mdio.get(&(phy, device, register)).copied()
}

fn set_mdio(card: &Card, phy: u32, device: u32, register: u32, value: u16) {
    card.state.lock().unwrap().beyond.mdio.insert((phy, device, register), value);
}

fn held(card: &Card, sync: usize) -> u32 {
    card.reg(sync)
}

#[test]
fn a_kr_backplane_negotiates_both_speeds() {
    let card = card(Mac::X552(Phy::Kr), 1);
    let (nic, jack) = start(&card);
    let control = kr(&card, LINK_CTRL_1);
    assert_eq!(control & (7 << 16), (1 << 16) | (1 << 18), "KX and KR");
    assert_eq!(control & (5 << 29), 5 << 29, "negotiation, restarted");
    assert_eq!(kr(&card, ST20), 0, "the X553's alone");
    assert_eq!(card.reg(SECRXCTRL), 0, "it has no security block");
    assert_eq!(held(&card, 0x1_0160), 0, "everything given back");
    assert!(!jack.tends());
    assert!(nic.link().up);
}

#[test]
fn an_x553_kr_l_port_offers_1_gigabit_alone() {
    let card = card(Mac::X553(Phy::KrOneGigabit), 0);
    let (nic, _) = start(&card);
    assert_eq!(kr(&card, LINK_CTRL_1) & (7 << 16), 1 << 16);
    let flex = kr(&card, ST20);
    assert_eq!(flex & (0x7 << 28), 0x4 << 28, "negotiated");
    assert_ne!(flex & (1 << 31), 0, "the firmware's restart");
    assert_eq!(nic.fastest(), 1_000);
    assert_eq!(held(&card, 0x1_5f78), 0, "given back, at the X553's place");
}

#[test]
fn sgmii_holds_1_gigabit() {
    let card = card(Mac::X553(Phy::Sgmii), 0);
    card.set_reg(HLREG0, 0);
    let _nic = start(&card);
    let control = kr(&card, LINK_CTRL_1);
    assert_eq!(control & (1 << 29), 0, "no negotiation");
    assert_eq!(control & (0x7 << 8), 0x2 << 8);
    assert_eq!(kr(&card, SGMII_CTRL), (1 << 12) | (1 << 19));
    assert_eq!(card.reg(HLREG0) & (1 << 16), 0, "MDIO's slow clock");
}

#[test]
fn an_x553_with_the_firmwares_phy_asks_it_for_the_link() {
    let card = card(Mac::X553(Phy::Firmware), 1);
    let (_nic, jack) = start(&card);
    let state = card.state.lock().unwrap();
    let [command] = state.beyond.commands[..] else { panic!("one command") };
    assert_eq!(command[0] & 0xffff, 5 | (20 << 8), "a PHY activity");
    assert_eq!(command[1], 1 | (2 << 16), "port 1's link set up");
    assert_eq!(u32::from_be(command[2]), 0x7 | (1 << 19) | (1 << 22));
    assert_ne!(state.regs[HLREG0 / 4] & (1 << 16), 0, "MDIO's fast clock");
    assert!(!jack.tends());
}

#[test]
fn a_firmware_with_no_host_interface_fails_the_start() {
    let card = card(Mac::X553(Phy::Firmware), 0);
    card.state.lock().unwrap().beyond.interface_off = true;
    let failed = start_with(&card, Interrupt::Polled, &mut |_| false).err();
    assert!(matches!(failed, Some(Error::Device(_))));
}

/// An X557 at `address` that has just been powered and has its copper up at
/// `speed` (7 is 10 Gb/s, 5 is 1).
fn x557(card: &Card, address: u32, speed: u16) {
    set_mdio(card, address, 1, 2, 0x31c3);
    set_mdio(card, address, 1, 0xcc02, 1);
    set_mdio(card, address, 0x1e, 0xc479, 0x8001);
    set_mdio(card, address, 7, 1, 1 << 2);
    set_mdio(card, address, 7, 0xc800, speed);
}

#[test]
fn an_x552s_internal_link_follows_the_copper() {
    let card = card(Mac::X552(Phy::X557), 0);
    x557(&card, 5, 7);
    let (mut nic, mut jack) = start(&card);
    assert_eq!(mdio(&card, 5, 0x1e, 0xc479), Some(1), "let go after power");
    assert_eq!(kr(&card, LINK_CTRL_1) & (0x7 << 8), 0x4 << 8, "forced to 10 Gb/s");
    assert!(jack.tends() && !jack.is_cage());
    assert!(nic.link().up);
    set_mdio(&card, 5, 7, 0xc800, 5);
    assert!(jack.tend(&mut no_delay).1.is_none());
    assert_eq!(kr(&card, LINK_CTRL_1) & (0x7 << 8), 0x2 << 8, "then to 1 Gb/s");
    set_mdio(&card, 5, 7, 1, 0);
    let (link, _) = jack.tend(&mut no_delay);
    nic.set_link(link.unwrap());
    assert!(!nic.link().up, "no cable, though the MAC's link to the X557 stays");
}

#[test]
fn an_x553_negotiates_with_its_x557_holding_the_firmwares_token() {
    let card = card(Mac::X553(Phy::X557), 0);
    // MDIO active, at address 3.
    card.set_reg(NW_MNG_IF_SEL, (1 << 1) | (3 << 3));
    x557(&card, 3, 7);
    card.state.lock().unwrap().beyond.token_busy = 2;
    let (_nic, jack) = start(&card);
    assert_eq!(mdio(&card, 3, 0x1e, 0xc479), Some(1));
    assert_eq!(kr(&card, LINK_CTRL_1) & (5 << 16), 5 << 16);
    assert!(!jack.tends());
    let state = card.state.lock().unwrap();
    let tokens = |kind| state.beyond.commands.iter().filter(|c| c[1] >> 8 == kind).count();
    assert_eq!(tokens(0), tokens(1) + 2, "each asked for and given back, two busy answers");
}

/// A module's memory, with its compliance byte for 10 Gb/s and its cable's.
fn module(ten: u8, cable: u8) -> [u8; 256] {
    let mut memory = [0; 256];
    (memory[0], memory[3], memory[8]) = (3, ten, cable);
    memory
}

/// The CS4227 as it is after power: its firmware loaded, not yet reset.
fn retimer(card: &Card) {
    let registers = BTreeMap::from([(0x181, 1), (0x5001, 1)]);
    card.state.lock().unwrap().wires.retimer = Some(registers);
}

fn retimer_register(card: &Card, register: u16) -> u16 {
    let state = card.state.lock().unwrap();
    state.wires.retimer.as_ref().unwrap().get(&register).copied().unwrap_or(0)
}

#[test]
fn an_x552_resets_its_retimer_and_sets_it_for_a_cable() {
    for port in [0, 1] {
        let card = card(Mac::X552(Phy::Sfp), port);
        retimer(&card);
        card.state.lock().unwrap().wires.module = Some(module(0, 4));
        let (_nic, mut jack) = start(&card);
        assert!(jack.is_cage());
        assert_eq!(retimer_register(&card, 2), 0x5aa5, "reset and marked");
        let pulses = card.state.lock().unwrap().wires.expander.len();
        assert_eq!(pulses, 4, "the line driven, up, down and up");
        assert_eq!(retimer_register(&card, 0x12b0 + (port as u16) * 0x1000), (2 << 1) | 1);
        let said = jack.tend(&mut no_delay).1.unwrap();
        assert_eq!(said.trouble, None);
        assert_eq!(card.reg(ESDP) & 2, 0, "the multiplexer back to port 0");
        assert_eq!(held(&card, 0x1_0160), 0);
    }
}

#[test]
fn a_retimer_already_reset_is_left_alone() {
    let card = card(Mac::X552(Phy::Sfp), 0);
    retimer(&card);
    card.state.lock().unwrap().wires.retimer.as_mut().unwrap().insert(2, 0x5aa5);
    let _nic = start(&card);
    assert!(card.state.lock().unwrap().wires.expander.is_empty());
}

#[test]
fn a_board_whose_retimer_does_not_answer_fails_the_start() {
    let card = card(Mac::X552(Phy::Sfp), 0);
    let failed = start_with(&card, Interrupt::Polled, &mut |_| false).err();
    assert!(matches!(failed, Some(Error::Device(_))));
}

#[test]
fn an_x553_drives_optics_itself_and_selects_their_rate() {
    let card = card(Mac::X553(Phy::SfpSfi), 0);
    let mut state = card.state.lock().unwrap();
    state.wires.module = Some(module(0x10, 0));
    state.wires.diagnostics = Some(Vec::new());
    drop(state);
    let (_nic, mut jack) = start(&card);
    let flex = kr(&card, ST20);
    assert_eq!(flex & (3 << 20), 1 << 20, "optics");
    assert_eq!(flex & (7 << 28), 3 << 28, "10 Gb/s");
    let written = card.state.lock().unwrap().wires.diagnostics.clone();
    assert_eq!(written, Some(std::vec![(0x6e, 8), (0x76, 8)]), "the rate selected");
    assert_eq!(jack.tend(&mut no_delay).1.unwrap().kind, "10GBASE-SR");
}

#[test]
fn a_copper_module_is_named_as_one_an_x553_cannot_drive() {
    let card = card(Mac::X553(Phy::SfpSfi), 0);
    let mut memory = module(0, 0);
    memory[6] = 1 << 3;
    card.state.lock().unwrap().wires.module = Some(memory);
    let (_nic, mut jack) = start(&card);
    let said = jack.tend(&mut no_delay).1.unwrap();
    assert_eq!(said.trouble, Some("the controller cannot drive this kind"));
}

#[test]
fn a_four_port_retimer_on_mdio_is_set_for_the_second_mac() {
    let card = card(Mac::X553(Phy::Sfp), 1);
    card.set_reg(NW_MNG_IF_SEL, 1 << 1);
    set_mdio(&card, 0, 0, 0x19f, 0x10);
    set_mdio(&card, 0, 0, 0x42b0, 0x100 | (4 << 1));
    let mut state = card.state.lock().unwrap();
    state.wires.module = Some(module(0, 4));
    state.nvm[0x45] = 1 << 4;
    drop(state);
    let _nic = start(&card);
    assert_eq!(mdio(&card, 0, 0, 0x42b0), Some(0x100 | (2 << 1) | 1));
    assert_eq!(kr(&card, ST20) & (7 << 28), 4 << 28, "the internal link negotiated");
}
