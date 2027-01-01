// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The table and the deck: the cloth, a card's face and its back, and what
//! shows where a pile is empty. [`Deck`] draws each card once at the size
//! the table has and shows it as a sprite from then on.

mod cloth;
mod deck;
mod face;
mod look;
mod shapes;

pub(crate) use cloth::{Mark, cloth, empty_place};
pub(crate) use deck::{Deck, Dress, MARGIN, Side, card_height, card_shape};
pub(crate) use look::Look;
