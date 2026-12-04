// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The startup screen (ADR 0964): the mark, 64 pixels high, above the ring,
//! 40 pixels square and 22 below it, the two centered on the screen, on the
//! navy glow. The kernel draws it while a quiet start goes on (ADR 0426),
//! with its hint at the bottom in the console's letters; the boot manager
//! draws it as it starts a system after its menu showed, so that the menu
//! gives way to the same picture the kernel then keeps.

use core::ops::Range;

use crate::Scale;
use crate::color::{self, Rgb};
use crate::glow::Glow;
use crate::mask::{Mask, mark};
use crate::ring::Ring;

/// The mark's height at scale 1.
pub const MARK_HEIGHT: usize = 64;
/// The ring's box at scale 1.
pub const RING_SIZE: usize = 40;
/// The room between the mark and the ring at scale 1.
pub const GAP: usize = 22;
/// The widest mark there is, at scale 2, which [`Startup::row`] holds a
/// row of.
const MARK_WIDEST: usize = 128;

/// The startup screen of a screen of a given size.
#[derive(Clone, Copy, Debug)]
pub struct Startup {
    glow: Glow,
    mark: Option<Mask<'static>>,
    /// The mark's top left corner.
    mark_at: (usize, usize),
    ring: Ring,
    /// The ring's box's top left corner.
    ring_at: (usize, usize),
}

impl Startup {
    /// The startup screen of a screen `width` by `height` pixels.
    #[must_use]
    pub fn new(width: usize, height: usize) -> Startup {
        let scale = Scale::for_width(width);
        let mark = mark(scale.px(MARK_HEIGHT)).filter(|mark| mark.width() <= MARK_WIDEST);
        let (mark_width, mark_height) =
            mark.map_or((0, scale.px(MARK_HEIGHT)), |mark| (mark.width(), mark.height()));
        let ring = scale.px(RING_SIZE);
        let top = height.saturating_sub(mark_height + scale.px(GAP) + ring) / 2;
        Startup {
            glow: Glow::new(width, height),
            mark,
            mark_at: (width.saturating_sub(mark_width) / 2, top),
            ring: Ring::new(ring),
            ring_at: (width.saturating_sub(ring) / 2, top + mark_height + scale.px(GAP)),
        }
    }

    /// The ring's box, as x, y, width and height: what changes as the
    /// start goes on.
    #[must_use]
    pub fn ring_rect(&self) -> (usize, usize, usize, usize) {
        (self.ring_at.0, self.ring_at.1, self.ring.size(), self.ring.size())
    }

    /// Calls `put` with the column and color of each pixel of row `y` in
    /// `columns`, left to right, with the ring filled to `per_mille` of
    /// 1000.
    pub fn row(
        &self,
        y: usize,
        columns: Range<usize>,
        per_mille: u32,
        mut put: impl FnMut(usize, Rgb),
    ) {
        let glow = self.glow.row(y);
        let columns = columns.start..columns.end.min(self.glow.size().0);
        // This row of the mark, if it crosses it.
        let mut marked = [0u8; MARK_WIDEST];
        let mark_row =
            self.mark.filter(|mark| (self.mark_at.1..self.mark_at.1 + mark.height()).contains(&y));
        if let Some(mark) = mark_row {
            mark.row(y - self.mark_at.1, |x, alpha| marked[x] = alpha);
        }
        let ring = (self.ring_at.1..self.ring_at.1 + self.ring.size())
            .contains(&y)
            .then(|| self.ring.at(per_mille));
        let ring_columns = self.ring_at.0..self.ring_at.0 + self.ring.size();
        for x in columns {
            let mut pixel = glow.pixel(x);
            if let Some(mark) = mark_row {
                let column = x.wrapping_sub(self.mark_at.0);
                if column < mark.width() && marked[column] != 0 {
                    pixel = color::blend(pixel, color::WHITE, marked[column]);
                }
            }
            if let Some(ring) = &ring
                && ring_columns.contains(&x)
            {
                pixel = ring.shade(x - self.ring_at.0, y - self.ring_at.1, pixel);
            }
            put(x, pixel);
        }
    }
}
