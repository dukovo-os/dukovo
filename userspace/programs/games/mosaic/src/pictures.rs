// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The 24 pictures under the boards, the reader of their files in
//! `pictures/`, and the colors of their small tiles, three by three to a tile
//! of the board. Which picture a board has and how it is cut are the board's
//! ([`crate::rules::seen::Seen::picture`], [`crate::rules::seen::Seen::cut`])
//! and follow from nothing about its mines.
//!
//! A file is lines of text. Empty lines and lines that begin with `#` are
//! skipped. The first other line is `name: ` and the picture's name; each
//! one after it is a shape, painted over those before. Places are whole
//! numbers on a canvas 192 wide and 96 high, which has no edge: the middle
//! square, from 48 to 144 across, holds the subject and is seen on every
//! board, and what lies around it is seen on wider or taller ones. A color is
//! `#rrggbb`, or `#rrggbbaa` to shine through.
//!
//! | Line | Paints |
//! |---|---|
//! | `sky Y COLOR Y COLOR …` | the whole canvas, from color to color downward |
//! | `rect COLOR X Y WIDTH HEIGHT` | a rectangle |
//! | `disc COLOR X Y RADIUS` | a disc about a middle |
//! | `oval COLOR X Y ACROSS DOWN` | an oval about a middle, with its two radii |
//! | `poly COLOR X Y X Y X Y …` | what lies within the corners |
//! | `line COLOR WIDTH X Y X Y …` | a round-ended line through the places |
//!
//! A file that is wrong is named with its line and column. To look at the
//! pictures, run `cargo test --release sheets -- --ignored`, which writes
//! them into sheets in the target folder.

mod read;
mod render;

#[cfg(test)]
mod tests;

pub use read::{Picture, PictureError, read};
pub use render::{DARK, LIGHT, Rgb, Shade, render};

/// How many pictures there are.
pub const COUNT: u8 = 24;

const FILES: [&str; COUNT as usize] = [
    include_str!("../pictures/01-lighthouse.txt"),
    include_str!("../pictures/02-two-koi.txt"),
    include_str!("../pictures/03-fox.txt"),
    include_str!("../pictures/04-moon-bay.txt"),
    include_str!("../pictures/05-heron.txt"),
    include_str!("../pictures/06-owl.txt"),
    include_str!("../pictures/07-cat.txt"),
    include_str!("../pictures/08-whale.txt"),
    include_str!("../pictures/09-tulips.txt"),
    include_str!("../pictures/10-volcano.txt"),
    include_str!("../pictures/11-rocket.txt"),
    include_str!("../pictures/12-balloon.txt"),
    include_str!("../pictures/13-butterfly.txt"),
    include_str!("../pictures/14-oak.txt"),
    include_str!("../pictures/15-toadstool.txt"),
    include_str!("../pictures/16-penguin.txt"),
    include_str!("../pictures/17-teapot.txt"),
    include_str!("../pictures/18-snail.txt"),
    include_str!("../pictures/19-cactus.txt"),
    include_str!("../pictures/20-windmill.txt"),
    include_str!("../pictures/21-crab.txt"),
    include_str!("../pictures/22-turtle.txt"),
    include_str!("../pictures/23-sunflower.txt"),
    include_str!("../pictures/24-castle.txt"),
];

/// The picture of `number`, from 0 to [`COUNT`] less 1.
///
/// # Errors
///
/// A number with no picture, or a file that is wrong.
pub fn picture(number: u8) -> Result<Picture, PictureError> {
    let file = FILES.get(usize::from(number));
    let none = PictureError { line: 1, column: 1, what: "there is no picture of this number" };
    read(file.ok_or(none)?)
}
