// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the igb and ixgbe drivers do with a port's lights, and what they
//! say of the frames the card lost, against the simulated cards of
//! [`super::lanes`].

use radix_nic::{Errors, Jack, Light, Nic};

use super::lanes::Sim;

/// LEDCTL as an NVM may set it up: the link's light inverted, and one that
/// blinks as frames come and go.
const USUAL: u32 = 0x0083_4742;

#[test]
fn the_lights_are_told_and_put_back() {
    for sim in Sim::by_registers() {
        let ledctl = if matches!(sim, Sim::Igb(..)) { 0x0e00 } else { 0x0200 };
        let (card, _lanes) = sim.open(2);
        sim.set(ledctl, USUAL);
        let mut jack = card.jack().unwrap();
        assert!(!jack.is_cage());
        jack.light(Light::On).unwrap();
        assert_eq!(sim.reg(ledctl), 0x0e0e_4e4e, "on, the one inverted still");
        jack.light(Light::Off).unwrap();
        assert_eq!(sim.reg(ledctl), 0x0f0f_4f4f);
        jack.light(Light::Usual).unwrap();
        assert_eq!(sim.reg(ledctl), USUAL);
    }
}

#[test]
fn the_frames_a_card_lost_add_up() {
    for sim in Sim::by_registers() {
        let (mut card, _lanes) = sim.open(6);
        assert_eq!(card.errors(), Errors::default());
        let (missed, queues) = match sim {
            Sim::Igb(..) => (0x4010, [0x2830, 0xc030 + 5 * 0x40]),
            _ => (0x3fa0 + 4 * 7, [0x1430, 0x1430]),
        };
        for _ in 0..2 {
            sim.set(0x4000, 3);
            sim.set(missed, 10);
            sim.set(queues[0], 1);
            sim.set(queues[1], 1);
            card.errors();
        }
        let of_queues = if queues[0] == queues[1] { 2 } else { 4 };
        let expected = Errors { damaged: 6, missed: 20 + of_queues };
        assert_eq!(card.errors(), expected);
        // Once it is stopped it is not asked again.
        card.stop();
        sim.set(0x4000, 3);
        assert_eq!(card.errors(), expected);
    }
}

#[test]
fn each_family_says_how_fast_it_is() {
    let speeds = Sim::by_registers().map(|sim| sim.open(1).0.fastest());
    assert_eq!(speeds, [1_000, 1_000, 10_000]);
}
