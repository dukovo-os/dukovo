// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Refusing a startup image whose stub has been revoked (ADR 0969).
//!
//! Each startup image carries the generation of its stub in `.sbat`. A
//! release that fixes a flaw in the stub raises [`MIN_STUB_GENERATION`], and
//! the boot manager of that release refuses any image below it. The
//! manager also writes the generation to the firmware's variable
//! `SbatLevel`, which only boot services can change, so an older manager
//! that is started later still refuses the images the newer one did. The
//! level a machine holds is the higher of the two.
//!
//! [`check`] is the decision for one image; [`level`] and [`raised`] are
//! the variable's. The program reads and writes the firmware's variable and
//! the image's file (`read.rs`, `start.rs`), and says [`Refusal::text`] on
//! the could-not-start screen.

use startup_image::pe::{self, Layout};
use startup_image::sbat::{self, STUB_COMPONENT};

use crate::words::Fixed;

include!(concat!(env!("OUT_DIR"), "/sbat_level.rs"));

/// The name of the firmware variable under Dukovo's vendor GUID that holds
/// the machine's level, as 4 bytes, little endian.
pub const LEVEL_VARIABLE: &str = "SbatLevel";

/// Why a startup image is not started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The stub's generation is below the machine's level.
    Revoked,
    /// The image's `.sbat` is missing or cannot be read, and Secure Boot is
    /// on.
    Unreadable,
}

impl Refusal {
    /// The reason the could-not-start screen shows.
    #[must_use]
    pub const fn text(self) -> &'static str {
        match self {
            Refusal::Revoked => Fixed::StubRevoked.text(),
            Refusal::Unreadable => Fixed::StubSbatUnreadable.text(),
        }
    }
}

/// Whether the startup image `image` (the file's bytes) may start on a
/// machine at `level`.
///
/// An image with no readable `dukovo-stub` line has no generation to
/// compare. With Secure Boot on that is refused, since nothing then vouches
/// for the image's age; with it off the image is taken, as test images made
/// before `.sbat` carried a generation are.
///
/// # Errors
///
/// [`Refusal`] with the reason the image does not start.
pub fn check(image: &[u8], level: u32, secure_boot: bool) -> Result<(), Refusal> {
    let generation = pe::sections(image, Layout::File)
        .ok()
        .and_then(|sections| sbat::parse(sections.get(".sbat")?.data).ok())
        .and_then(|entries| sbat::generation(&entries, STUB_COMPONENT));
    match generation {
        Some(generation) if generation < level => Err(Refusal::Revoked),
        Some(_) => Ok(()),
        None if secure_boot => Err(Refusal::Unreadable),
        None => Ok(()),
    }
}

/// The machine's level: the higher of `minimum`, the manager's own, and
/// the number `SbatLevel` holds. A variable that is not 4 bytes holds none.
#[must_use]
pub fn level(minimum: u32, variable: Option<&[u8]>) -> u32 {
    minimum.max(stored(variable))
}

/// The bytes to write to `SbatLevel` so that it holds `minimum`, or none
/// when it holds that or more already.
#[must_use]
pub fn raised(minimum: u32, variable: Option<&[u8]>) -> Option<[u8; 4]> {
    (stored(variable) < minimum).then(|| minimum.to_le_bytes())
}

fn stored(variable: Option<&[u8]>) -> u32 {
    variable.and_then(|bytes| <[u8; 4]>::try_from(bytes).ok()).map_or(0, u32::from_le_bytes)
}

#[cfg(test)]
mod tests;
