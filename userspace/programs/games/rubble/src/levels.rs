// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The 24 walls of the journey, in four places of six. Each is a `.rubble`
//! file in `levels/`, which the reader of every wall reads
//! ([`crate::walls::read`]).

use crate::walls::{Wall, read};

/// How many levels there are.
pub const COUNT: u8 = 24;
/// How many of them lie in each of the four places.
pub const OF_A_PLACE: u8 = 6;

const FILES: [&str; COUNT as usize] = [
    include_str!("../levels/01-first-arch.rubble"),
    include_str!("../levels/02-steps.rubble"),
    include_str!("../levels/03-the-lintel.rubble"),
    include_str!("../levels/04-twin-piers.rubble"),
    include_str!("../levels/05-viaduct.rubble"),
    include_str!("../levels/06-bell-frame.rubble"),
    include_str!("../levels/07-city-gate.rubble"),
    include_str!("../levels/08-keystone.rubble"),
    include_str!("../levels/09-row-houses.rubble"),
    include_str!("../levels/10-towers.rubble"),
    include_str!("../levels/11-market-hall.rubble"),
    include_str!("../levels/12-ramparts.rubble"),
    include_str!("../levels/13-shopfront.rubble"),
    include_str!("../levels/14-hothouse.rubble"),
    include_str!("../levels/15-bottle-rack.rubble"),
    include_str!("../levels/16-the-kiln.rubble"),
    include_str!("../levels/17-skylight.rubble"),
    include_str!("../levels/18-chandelier.rubble"),
    include_str!("../levels/19-cable-car.rubble"),
    include_str!("../levels/20-the-lodge.rubble"),
    include_str!("../levels/21-icefall.rubble"),
    include_str!("../levels/22-radio-mast.rubble"),
    include_str!("../levels/23-the-dome.rubble"),
    include_str!("../levels/24-the-cross.rubble"),
];

/// The level of `number`, from 1 to [`COUNT`]; none for any other.
#[must_use]
pub fn level(number: u8) -> Option<Wall> {
    let file = FILES.get(usize::from(number).checked_sub(1)?)?;
    // A test reads every file.
    read(file.as_bytes()).ok()
}

#[cfg(test)]
mod tests;
