// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! From return addresses to lines of the app's code.

use std::path::Path;

use crate::advice::Place;

/// The lines of the app's own code among `frames`, addresses in the file of
/// `program`, innermost first. None are found: `program`'s debug lines are
/// not read.
#[must_use]
pub fn own(_program: &Path, _frames: &[u64]) -> Vec<Place> {
    Vec::new()
}
