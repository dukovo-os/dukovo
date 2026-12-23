// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a measuring build counts of the renderer's work, since the program
//! started.

use std::sync::atomic::{AtomicU64, Ordering};

static GLYPHS: AtomicU64 = AtomicU64::new(0);
static PIXELS: AtomicU64 = AtomicU64::new(0);
static COPIED: AtomicU64 = AtomicU64::new(0);

/// The renderer's counters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// Glyphs rasterized.
    pub glyphs: u64,
    /// Pixels drawn or cleared, tile by tile.
    pub pixels: u64,
    /// Bytes copied from drawn tiles into what they were drawn for.
    pub copied: u64,
}

/// The counters as they are now.
#[must_use]
pub fn counts() -> Counts {
    Counts {
        glyphs: GLYPHS.load(Ordering::Relaxed),
        pixels: PIXELS.load(Ordering::Relaxed),
        copied: COPIED.load(Ordering::Relaxed),
    }
}

pub(crate) fn glyph() {
    GLYPHS.fetch_add(1, Ordering::Relaxed);
}

/// A draw of `pixels` pixels, which copied `copied` bytes of tiles.
pub(crate) fn drawn(pixels: u64, copied: u64) {
    PIXELS.fetch_add(pixels, Ordering::Relaxed);
    COPIED.fetch_add(copied, Ordering::Relaxed);
}
