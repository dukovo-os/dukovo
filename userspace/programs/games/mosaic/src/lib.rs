// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Mine Mosaic: a board of mines with a picture under it. The rules are in
//! [`rules`], the proofs about closed tiles in [`solver`], the pictures in
//! [`pictures`], the words for a board in [`say`] and what is kept on the
//! disk in [`kept`]. The window is opened by [`launch`].

#![forbid(unsafe_code)]

mod app;
mod draw;
pub mod kept;
pub mod pictures;
pub mod preferences;
pub mod rules;
pub mod say;
pub mod solver;

pub use app::launch;
