// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! DukUI's pixels: the scene that widgets record and the renderer that
//! draws it (sections 36.1 to 36.3 of the DukUI design).
//!
//! Widgets record a display list per layer into a [`scene`]; the render
//! thread draws its damage with vello_cpu's 8-bit pipeline, in tiles of one
//! fixed grid, so the pixels are the same on one core or sixty-four. On the
//! scalar path, which tests use, they are the same on every processor;
//! the SIMD paths apps use stay within a step a channel of it (ADRs 1029
//! and 1051). Text is drawn from a cache of each glyph's coverage, in gray
//! or LCD ([`glyph`]); the system's icons are read from their SVG files and
//! drawn as shapes ([`icon`]). Two pictures of a window are compared here
//! too ([`picture`]), for the tests of apps and what reads what those leave
//! ([`kept`]). This crate depends on no other DukUI or Dukovo crate, so it
//! builds and is tested the same on the Linux, Windows and macOS hosts. Apps
//! reach its types through `dukui`.
#![forbid(unsafe_code)]

/// Runs a statement in measuring builds alone, so that no other build pays
/// for a count.
macro_rules! measure {
    ($counted:expr) => {
        #[cfg(feature = "measure")]
        {
            $counted;
        }
    };
}

pub mod backdrop;
pub mod color;
pub mod compose;
pub mod damage;
mod effects;
pub mod geometry;
pub mod glyph;
#[cfg(feature = "testing")]
pub mod golden;
pub mod gpu;
pub mod gradient;
pub mod icon;
pub mod image;
pub mod kept;
pub mod layer;
pub mod live;
#[cfg(feature = "measure")]
pub mod measure;
pub mod motion;
pub mod painter;
pub mod paper;
pub mod picture;
pub mod scene;
pub mod sprite;
pub mod stroke;
pub mod sums;
pub mod tiles;
pub mod tuning;
#[cfg(feature = "testing")]
pub mod words;
