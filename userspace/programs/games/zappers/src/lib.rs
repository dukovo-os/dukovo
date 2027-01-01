// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Zenith Zappers: a small ship under a sky of drones. The rules are in
//! [`rules`] and the twenty stages, each a figure of stars, in [`stages`];
//! what stays on the disk is in [`kept`]. [`launch`] opens the window, in
//! which `draw` paints the sky and `world` plays.

#![forbid(unsafe_code)]

mod app;
mod draw;
pub mod kept;
pub mod preferences;
pub mod rules;
pub mod stages;
mod world;

pub use app::launch;
