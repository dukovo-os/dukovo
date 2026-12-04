// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The look of the boot screens (ADR 0964): what the boot manager's menu
//! and the kernel's startup screen draw with, so that the picture runs on
//! unbroken from the menu to the sign-in.
//!
//! - [`color`]: the colors, as the locked design names them.
//! - [`Scale`]: how much larger everything is drawn on a wide screen.
//! - [`Glow`]: the navy ground with its glow at the center, dithered.
//! - [`Ring`]: the ring that fills as a start goes on.
//! - [`Mask`]: a run-length coded alpha mask, the form the mark and the
//!   boot menu's letters are kept in; [`mark`] is the mark at each size.
//! - [`Startup`]: the startup screen, the mark above the ring on the glow.
//!
//! Everything works a row at a time and calls back with each pixel's
//! color, so that the kernel draws straight into the framebuffer, or a row
//! at a time for a screen it sends, and the boot manager into its back
//! buffer, with the same arithmetic. There is no floating point: the
//! kernel has none. `ob` writes masks with the `make` feature, and draws
//! the boot tests' reference pictures with this crate on the host.
//!
//! When the kernel's startup screen and the boot manager's differ, compare
//! [`Startup`]'s rows: both call it.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

#[cfg(any(test, feature = "make"))]
extern crate alloc;

pub mod color;
mod glow;
mod mask;
mod ring;
mod startup;

pub use color::Rgb;
pub use glow::{Glow, GlowRow};
pub use mask::{Mask, MaskError, mark};
#[cfg(any(test, feature = "make"))]
pub use mask::{encode, marks_file};
pub use ring::{Ring, RingAt};
pub use startup::{GAP, MARK_HEIGHT, RING_SIZE, Startup};

/// How much larger the look is drawn, in halves: 2 is the size the design
/// gives, 3 is half as large again and 4 twice as large.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Scale(u8);

impl Scale {
    /// The design's own size.
    pub const ONE: Scale = Scale(2);
    /// Half as large again, from 2560 pixels wide.
    pub const ONE_AND_A_HALF: Scale = Scale(3);
    /// Twice as large, from 3840 pixels wide.
    pub const TWO: Scale = Scale(4);
    /// Every scale, smallest first.
    pub const ALL: [Scale; 3] = [Scale::ONE, Scale::ONE_AND_A_HALF, Scale::TWO];

    /// The scale for a screen `width` pixels wide: 1 below 2560, 1.5 from
    /// 2560 and 2 from 3840 (design 3.6.8).
    #[must_use]
    pub const fn for_width(width: usize) -> Scale {
        if width >= 3840 {
            Scale::TWO
        } else if width >= 2560 {
            Scale::ONE_AND_A_HALF
        } else {
            Scale::ONE
        }
    }

    /// The scale in halves (2, 3 or 4).
    #[must_use]
    pub const fn halves(self) -> u8 {
        self.0
    }

    /// `pixels` of the design's size at this scale, rounded to the nearest
    /// pixel (halves up).
    #[must_use]
    pub const fn px(self, pixels: usize) -> usize {
        (pixels * self.0 as usize).div_ceil(2)
    }
}

#[cfg(test)]
mod tests;
