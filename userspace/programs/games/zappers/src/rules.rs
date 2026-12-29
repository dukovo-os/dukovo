// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The game: the ship, the drones in their figures, the bosses, the Zap, the
//! points and what happens next. No window, no clock and no randomness but a
//! [`dukui::Random`], and whole numbers only, so the same choice, seed and
//! inputs give the same game on every computer, also when it is kept half
//! way.
//!
//! A [`Game`] goes on by steps ([`Game::step`]), each with what the person
//! does in it ([`Input`]), and answers with every [`Event`] of the step.
//! There are [`Game::steps_a_second`] of them. What a person may see is
//! [`seen::Seen`], and nothing else comes out of the game.
//!
//! Places are numbers with 8 bits of fraction ([`Place`]). What flies a curve
//! has its place worked out from the curve at each step, and what hangs in a
//! figure from the time, so nothing is ever a little off and then a little
//! more. Whatever moves is swept from where it was to where it is, so nothing
//! passes through anything.
//!
//! # Where the design leaves a choice open
//!
//! - The ship keeps its speed when help makes the game slower. After the
//!   pointer it goes at most 12 units in a step, and what it meets on that
//!   way hits it.
//! - A shot hits when its middle comes within 2 units of the core. It passes
//!   near within 14 units of the core's edge, which fills the meter once it
//!   is past. While nothing can hit the ship, no shot fills it.
//! - A volley counts once for the two shots in the air and for accuracy,
//!   however many bolts it has, and hits when one of them does.
//! - A drone on its way to its seat, or back to it, brings the points of one
//!   in place, and does not fill the meter. The two Darts that come off a
//!   Seed, and those that come with a boss, have no seat and leave for good.
//! - A Seed that the Zap takes does not split. The Zap goes past a boss's
//!   rings, but not to what is still shut. With nothing in the sky it stays
//!   full.
//! - Nothing fires from nearer than 110 units to the ship, nor below the
//!   figures. A pair of shots is one at the ship and one beside it, toward
//!   the middle of the field.
//! - A shield that breaks leaves half a second of cover. The two seconds of
//!   cover begin when a lost ship is back, and nothing dives or fires until
//!   then.
//! - The powers wait while a cleared stage's card stands, and capsules still
//!   fall then.
//! - The Loom, which has one part, leaves a capsule at half its strength. A
//!   boss beaten takes its Darts and shots with it. For its stage no ship
//!   lost brings 2,000 points instead of 500.
//! - The Orrery's rings have three gaps of 56 degrees each, and the Zenith's
//!   plates leave two of 84. A core can be reached from anywhere below it,
//!   and its shots leave through the gaps.
//! - A dive begins with half a circle over the top of the drone's place. None
//!   begins while more of the drones that were called are out of sight than
//!   hang in the figure, and a turn that comes while none hangs there waits
//!   for the first.
//! - Endless begins with the second round, which is a step harder than the
//!   first.
//!
//! When a game goes wrong, keep it (it is its whole state) and step it in a
//! test.

mod boss;
mod choice;
mod drone;
mod figure;
mod flight;
mod game;
mod help;
mod hits;
mod place;
mod powers;
pub mod seen;
mod ship;
mod shot;
mod sky;
mod way;
mod zap;

#[cfg(test)]
pub(crate) mod tests;

pub use boss::{Boss, Part, Shape};
pub use choice::{Choice, Speed};
pub use drone::Kind;
pub use game::{Ending, Event, Game, Status};
pub use help::Help;
pub use place::{Place, Turn};
pub use powers::Power;
pub use ship::{Input, Steer};

pub(crate) use ship::Ship;

pub(crate) use figure::{Dives, Entry, First, Moves, Seat, Side, Wave};

/// How many steps a game goes on by in a second, unless help slows it.
pub const STEPS: u32 = 240;
/// The field's width, in a [`Place`]'s numbers: 480 units.
pub const WIDTH: i32 = 480 * Place::UNIT;
/// The field's height: 640 units.
pub const HEIGHT: i32 = 640 * Place::UNIT;

/// The middle of the field from side to side.
pub(crate) const MIDDLE: i32 = WIDTH / 2;
/// How long a stage's card shows before anything comes: two seconds.
pub(crate) const OPENING: u32 = 2 * STEPS;
