// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The game: the wall, the balls, the paddle, what falls and what comes of
//! it. No window, no clock and no randomness but a [`dukui::Random`], so the
//! same choice, seed and inputs give the same game on every computer, also
//! when it is kept half way.
//!
//! A [`Game`] takes a step of a 240th of a second at a time ([`Game::step`]),
//! which answers with every [`Event`] of it. What a person may see is
//! [`seen::Seen`], with places before and after the step, and nothing else
//! comes out of the game.
//!
//! # Numbers
//!
//! - **Places** are whole numbers of [`field::UNIT`]s, 65,536 to a unit of
//!   the field: `i32` with 16 bits of fraction. The finest thing that moves,
//!   a ball at 126 units a second, goes half a unit a step, and with 8 bits
//!   its way would be off by up to four tenths of a degree. The field is 800 units
//!   wide and a place may be 32,767, so nothing overflows; products are
//!   `i64`.
//! - **A way** is an angle in tenths of a degree with a side and an up or
//!   down ([`Way`]), not a pair of speeds. A bounce changes the side or the
//!   up, and the angle only where a rule says so, so a ball that has bounced
//!   a million times is as fast and as steep as at first. What a step loses
//!   in rounding is under a 65,536th of a unit and nothing is worked out
//!   from it but the place.
//! - **Sines** come from a table that the compiler fills with whole numbers.
//!
//! # Where the design leaves a choice open
//!
//! - The wall's top row hangs 30 units under the top of the field, as it is
//!   drawn, and holds on to it all the same. A ball fits through.
//! - A ball meets a brick as a square of its size would, so a bounce turns it
//!   from left to right or upside down and never to an odd angle.
//! - A new ball lies on the middle of the paddle and leaves 15 degrees off
//!   upright, to the side the paddle moved to last. A ball that Catch holds
//!   leaves by its place, as if it bounced there, by itself when Catch ends.
//! - The time of the powers goes by while a ball flies, as the strip shows
//!   it: nobody loses any while every ball lies on the paddle.
//! - A paddle that comes from the side under a ball that is no lower than its
//!   own middle still sends it up.
//! - A ball that breaks a brick brings the brick's points once: a crack
//!   brings none.
//! - What comes loose with one brick is one fall and is counted together,
//!   also when it is in several pieces. Its bricks burst one by one, as each
//!   gets to the paddle or the ground.
//! - A capsule that surely comes, out of mossy stone or a fall, waits until
//!   fewer than two fall, and then comes from where its brick was. Other
//!   bricks have none while two fall.
//! - Wide, Easy, Triple and Catch come three times as often as Life, which
//!   doesn't come to somebody with all lives.
//! - What falls goes on falling when a life is lost, and a capsule can be
//!   caught before the next ball is sent. A cleared level takes capsules and
//!   powers with it.
//! - Clearing a level brings 100 times its number and 50 for each life left.
//!   A person's own wall counts as number 1.
//! - Turning a ball out of a circle makes its way flatter at each bounce, up
//!   to the flattest there is, then steeper again, so it goes through every
//!   way there is.
//!
//! When a game goes wrong, keep it (it is its whole state) and step it in a
//! test.

mod ball;
mod bricks;
mod capsule;
mod choice;
mod fall;
pub mod field;
mod game;
mod help;
pub mod seen;
mod sweep;
mod way;

#[cfg(test)]
pub(crate) mod tests;

pub use bricks::Brick;
pub use capsule::Power;
pub use choice::{Choice, Speed};
pub(crate) use fall::points as points_of_a_fall;
pub use field::Point;
pub use game::{Ending, Event, Floor, Game, Input, Refused, STEPS, Status, Surface};
pub use help::Help;
pub use way::Way;
