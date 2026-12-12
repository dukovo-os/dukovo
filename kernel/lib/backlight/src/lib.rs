// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a laptop panel's backlight needs that touches no hardware (Phase
//! 22, ADR 1135): the kernel's `backlight` and `acpi::video` modules read
//! and write the machine, and decide with what is here.
//!
//! - [`levels`]: the brightness levels ACPI video's `_BCL` lists, as
//!   Linux sorts them, and what `_BQC` answers, a level or, on some
//!   firmware, the level's index;
//! - [`pwm`]: Intel's panel PWM registers, which PCH families have them,
//!   and what the registers say;
//! - [`choice`]: which of the two backlights, if either, drives the
//!   panel.
//!
//! Everything is tested on the build host (`cargo test` in this folder).

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

pub mod choice;
pub mod levels;
pub mod pwm;

#[cfg(test)]
mod tests;
