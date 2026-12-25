// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The scroll ring: a scroll layer's rows, kept around an origin that
//! moves as it scrolls (section 35.4).
//!
//! The content is cut into bands of [`TILE`] rows, band `k` holding rows
//! `k * TILE` up to the next band. The ring is one picture of whole bands,
//! band `k` in the slot `k` modulo the slots, so a scroll draws only the
//! bands that came into reach and moves no row already drawn. A band's
//! rows start a tile, so a row is drawn with the same tiles, and so the
//! same pixels, wherever it lies in the ring; and the bands in view show
//! as at most two runs, split where the ring wraps.

use std::ops::Range;

use crate::damage::Damage;
use crate::scene::Scene;
use crate::tiles::{Content, Picture, Piece, PixelRect, Renderer, TILE, TileWorkers};

/// The rows of a band.
const BAND: u32 = TILE as u32;

/// The most slots a ring has: its picture is at most `u16::MAX` rows.
const MOST_SLOTS: u32 = u16::MAX as u32 / BAND;

/// The bands a scroll layer `view` rows tall, scrolled to `offset`, wants
/// held: those in view and those `reach` rows beyond it on each side, of
/// content `length` rows long.
pub(crate) fn wanted(offset: i64, view: u32, reach: u32, length: u32) -> Range<u32> {
    let (view, reach) = (i64::from(view), i64::from(reach));
    let rows = rows_within(offset - reach, offset + view + reach, length);
    rows.start / BAND..rows.end.div_ceil(BAND)
}

/// The content rows of `band`, of content `length` rows long.
fn rows_of(band: u32, length: u32) -> Range<u32> {
    let start = band.saturating_mul(BAND);
    start.min(length)..band.saturating_add(1).saturating_mul(BAND).min(length)
}

/// The content rows from `top` to `bottom` there are, of content `length`
/// rows long.
pub(crate) fn rows_within(top: i64, bottom: i64, length: u32) -> Range<u32> {
    let row = |at: i64| u32::try_from(at.clamp(0, i64::from(length))).unwrap_or(length);
    row(top)..row(bottom).max(row(top))
}

/// Run of bands that show as one piece: content row = ring row + `shift`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Run {
    /// A content row less the ring row that holds it.
    pub(crate) shift: i64,
    /// The content rows it shows.
    pub(crate) rows: Range<u32>,
}

/// A scroll layer's rows, in whole bands around a moving origin.
#[derive(Debug)]
pub(crate) struct Ring {
    picture: Picture,
    /// The band each slot holds.
    held: Vec<Option<u32>>,
}

impl Ring {
    /// The rows of the picture a ring needs for a view `view` rows tall and
    /// `reach` rows beyond it on each side: enough whole bands for them
    /// wherever the view's top falls in a band.
    pub(crate) fn rows_for(view: u16, reach: u32) -> u16 {
        let slots = (u32::from(view) + 2 * reach).div_ceil(BAND) + 1;
        u16::try_from(slots.min(MOST_SLOTS) * BAND).unwrap_or(u16::MAX)
    }

    /// A ring in `picture`, which [`Ring::rows_for`] sized, holding no band.
    pub(crate) fn new(picture: Picture) -> Self {
        let slots = usize::from(picture.height() / TILE);
        Self { picture, held: vec![None; slots] }
    }

    /// Its picture, for its memory to be used again.
    pub(crate) fn into_picture(self) -> Picture {
        self.picture
    }

    /// Its picture.
    pub(crate) fn picture(&self) -> &Picture {
        &self.picture
    }

    /// Whether it was made for a view `view` rows tall and `reach` beyond.
    pub(crate) fn fits(&self, width: u16, view: u16, reach: u32) -> bool {
        self.picture.width() == width && self.picture.height() == Ring::rows_for(view, reach)
    }

    /// The bands it holds.
    #[cfg(test)]
    pub(crate) fn held(&self) -> impl Iterator<Item = u32> + '_ {
        self.held.iter().flatten().copied()
    }

    /// Forgets every band, as a change to all of the content does.
    pub(crate) fn forget(&mut self) {
        self.held.fill(None);
    }

    /// Forgets each band that has a row outside the content's rows `rows`.
    pub(crate) fn forget_outside(&mut self, rows: &Range<u32>) {
        let within = |band: u32| {
            let its = rows_of(band, u32::MAX);
            rows.start <= its.start && its.end <= rows.end
        };
        for held in &mut self.held {
            held.take_if(|band| !within(*band));
        }
    }

    /// Draws each band of `bands` it does not hold whose rows `scene` has.
    /// The scene's row 0 is the content's row `recorded.start`, and it has
    /// the content's rows `recorded` of `length`. Returns whether it holds
    /// all of `bands` after.
    pub(crate) fn draw(
        &mut self,
        renderer: &Renderer,
        scene: &Scene,
        (recorded, length): (&Range<u32>, u32),
        bands: Range<u32>,
        workers: &dyn TileWorkers,
    ) -> bool {
        let mut all = true;
        let mut drawn = Vec::new();
        for band in bands {
            if self.holds(band) {
                continue;
            }
            let rows = rows_of(band, length);
            if rows.start < recorded.start || rows.end > recorded.end {
                all = false;
                continue;
            }
            let slot = self.slot(band);
            drawn.push((self.shift(band), self.slot_rect(slot)));
            self.held[slot] = Some(band);
        }
        if !self.paint(renderer, scene, recorded.start, &drawn, workers) {
            // Pixels it could not write are not held.
            for (_, rect) in &drawn {
                self.held[usize::from(rect.y / TILE)] = None;
            }
            return false;
        }
        all
    }

    /// Whether a band of `bands` that the scene's `recorded` rows of
    /// `length` hold is not drawn.
    pub(crate) fn lacks(&self, bands: Range<u32>, recorded: &Range<u32>, length: u32) -> bool {
        bands.into_iter().any(|band| {
            let rows = rows_of(band, length);
            !self.holds(band) && recorded.start <= rows.start && rows.end <= recorded.end
        })
    }

    /// Of `bands`, the one nearest the bands `shown` that it does not hold
    /// and whose rows the scene's `recorded` rows of `length` hold.
    pub(crate) fn nearest_lacking(
        &self,
        bands: Range<u32>,
        shown: &Range<u32>,
        (recorded, length): (&Range<u32>, u32),
    ) -> Option<u32> {
        let away = |band: u32| {
            if band < shown.start {
                shown.start - band
            } else {
                (band + 1).saturating_sub(shown.end)
            }
        };
        bands
            .filter(|band| self.lacks(*band..*band + 1, recorded, length))
            .min_by_key(|band| away(*band))
    }

    /// Draws again the rows of the bands it holds that `changed` names, in
    /// the pixels of `scene`, whose row 0 is the content's row
    /// `recorded.start` and which has the content's rows `recorded` of
    /// `length`. A band the scene does not wholly hold is forgotten
    /// instead, as is any band it could not draw.
    pub(crate) fn redraw(
        &mut self,
        renderer: &Renderer,
        scene: &Scene,
        (recorded, length): (&Range<u32>, u32),
        changed: &Damage,
        workers: &dyn TileWorkers,
    ) {
        let first = i64::from(recorded.start);
        let mut drawn = Vec::new();
        for slot in 0..self.held.len() {
            let Some(band) = self.held[slot] else { continue };
            let top = i64::from(rows_of(band, u32::MAX).start) - first;
            // A row of the scene lies this far above the ring's row that holds it.
            let into_ring = i64::from(self.slot_rect(slot).y) - top;
            let mut rects = Damage::new();
            for rect in changed.rects() {
                let rows = rows_within(top, top + i64::from(BAND), u32::MAX);
                let (y0, y1) = (i64::from(rect.y), i64::from(rect.bottom()));
                let (y0, y1) = (y0.max(i64::from(rows.start)), y1.min(i64::from(rows.end)));
                if y0 < y1 {
                    let x1 = i64::from(rect.right());
                    let (y0, y1) = (y0 + into_ring, y1 + into_ring);
                    rects.add(PixelRect::spanning(i64::from(rect.x), y0, x1, y1));
                }
            }
            if rects.is_empty() {
                continue;
            }
            let rows = rows_of(band, length);
            if rows.start < recorded.start || rows.end > recorded.end {
                self.held[slot] = None;
                continue;
            }
            drawn.extend(rects.rects().iter().map(|rect| (self.shift(band), *rect)));
        }
        if !self.paint(renderer, scene, recorded.start, &drawn, workers) {
            for (_, rect) in &drawn {
                self.held[usize::from(rect.y / TILE)] = None;
            }
        }
    }

    /// The runs of bands it holds that show the content rows `rows`, each a
    /// piece of the ring that is whole in its picture. A band it does not
    /// hold shows nothing.
    pub(crate) fn runs(&self, rows: Range<u32>) -> Vec<Run> {
        let mut runs: Vec<Run> = Vec::new();
        if rows.is_empty() {
            return runs;
        }
        for band in rows.start / BAND..rows.end.div_ceil(BAND) {
            if !self.holds(band) {
                continue;
            }
            let shift = self.shift(band);
            let band_rows = rows_of(band, rows.end);
            let shown = band_rows.start.max(rows.start)..band_rows.end;
            match runs.last_mut() {
                Some(run) if run.shift == shift && run.rows.end == shown.start => {
                    run.rows.end = shown.end;
                }
                _ => runs.push(Run { shift, rows: shown }),
            }
        }
        runs
    }

    /// The content rows `rows` that are in no band it holds, in runs from
    /// the top.
    pub(crate) fn gaps(&self, rows: Range<u32>) -> Vec<Range<u32>> {
        let mut gaps: Vec<Range<u32>> = Vec::new();
        for band in rows.start / BAND..rows.end.div_ceil(BAND) {
            if self.holds(band) {
                continue;
            }
            let its = rows_of(band, rows.end);
            let start = its.start.max(rows.start);
            match gaps.last_mut() {
                Some(gap) if gap.end == start => gap.end = its.end,
                _ => gaps.push(start..its.end),
            }
        }
        gaps
    }

    /// Whether it holds `band`.
    fn holds(&self, band: u32) -> bool {
        self.held[self.slot(band)] == Some(band)
    }

    /// A row of `band` less the ring row that holds it.
    fn shift(&self, band: u32) -> i64 {
        i64::from(band) * i64::from(BAND) - i64::from(self.slot_rect(self.slot(band)).y)
    }

    /// The slot that holds `band`.
    fn slot(&self, band: u32) -> usize {
        band as usize % self.held.len()
    }

    /// The rectangle of the picture's pixels that `slot` is.
    fn slot_rect(&self, slot: usize) -> PixelRect {
        let y = u16::try_from(slot).map_or(u16::MAX, |slot| slot.saturating_mul(TILE));
        PixelRect { x: 0, y, width: self.picture.width(), height: TILE }
    }

    /// Draws `scene`, whose row 0 is the content's row `first`, into each
    /// rectangle of the ring that `drawn` names with its band's shift: one
    /// stack for each run of slots that does not wrap. Returns whether it
    /// could: not while a frame still draws from the picture.
    fn paint(
        &mut self,
        renderer: &Renderer,
        scene: &Scene,
        first: u32,
        drawn: &[(i64, PixelRect)],
        workers: &dyn TileWorkers,
    ) -> bool {
        if drawn.is_empty() {
            return true;
        }
        let mut shifts: Vec<i64> = drawn.iter().map(|(shift, _)| *shift).collect();
        shifts.sort_unstable();
        shifts.dedup();
        let Some(mut target) = self.picture.pixels() else { return false };
        for shift in shifts {
            let rects: Vec<PixelRect> =
                drawn.iter().filter(|(its, _)| *its == shift).map(|(_, rect)| *rect).collect();
            let at = i32::try_from(i64::from(first) - shift).unwrap_or(i32::MAX);
            let content = Content::Scene { scene, at: (0, at) };
            renderer.draw_stack(
                &[Piece { content, clip: None, opacity: 1.0 }],
                &mut target,
                &rects,
                workers,
            );
        }
        true
    }
}
