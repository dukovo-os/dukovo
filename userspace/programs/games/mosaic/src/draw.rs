// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How the board and its pictures look. Everything here is drawn from
//! [`Seen`](crate::rules::seen::Seen) and the choices of the person, so what
//! lies under a closed tile cannot show.
//!
//! | Module | What it draws |
//! |---|---|
//! | [`look`] | The colors, from `look.toml` |
//! | [`field`] | Where the tiles of a board lie in a view |
//! | [`small`] | A picture in small tiles |
//! | [`kit`] | What a board is put together from, each drawn once and kept |
//! | [`board`] | A board: its tiles, the marks on them, and the picture of a win |
//!
//! A tile that shows something wrong is drawn wrong in [`board`] or, if it is
//! wrong everywhere, in [`kit`].

pub(crate) mod board;
pub(crate) mod field;
pub(crate) mod kit;
pub(crate) mod look;
pub(crate) mod small;

pub(crate) use board::{Easel, Marks, Shown};
pub(crate) use field::Field;
pub(crate) use kit::Kept;
pub(crate) use look::{Contrast, Look};
