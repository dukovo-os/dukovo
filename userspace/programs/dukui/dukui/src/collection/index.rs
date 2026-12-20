// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A list's index of its sections and zooming out to them (section 13.1).
//!
//! `.section_index()` shows a strip of the sections' short names at the
//! list's end edge, which a press or a drag jumps along, and which the
//! keyboard reaches as a list of links after the list ([`strip`]).
//! `.sections_zoom()` lets Zoom Out show only the headers, as a grid to
//! pick one from ([`zoom`]). The sections' names are the first texts of
//! their headers ([`names`]); the strip's slots, when the sections are
//! more than fit, are in [`slots`].

mod names;
mod slots;
mod strip;
mod zoom;

#[cfg(all(test, feature = "testing"))]
mod tests;

pub(crate) use names::first_words;
pub(crate) use slots::{first_of, short};
pub(crate) use strip::Strip;
pub(crate) use zoom::Zoom;

/// What a list keeps for its index and its zooming.
#[derive(Default)]
pub(crate) struct Index {
    pub(crate) strip: Strip,
    pub(crate) zoom: Zoom,
}
