// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The base's own pixels, kept while a layer moves over it.
//!
//! Where a layer moves, each frame draws again what it leaves and what it
//! comes over. A base with a hundred shadowed cards takes longer to draw
//! there than a refresh lasts, and it is the same at every frame. So the
//! base is drawn into pixels of its own, block by block as a layer first
//! comes over them, and each frame then copies them.

use crate::geometry::Transform;
use crate::layer::Pool;
use crate::scene::Scene;
use crate::tiles::{Content, Picture, Piece, PixelRect, Renderer, TileWorkers, replaced};

/// The side of a block, in pixels: small enough that a slow layer brings
/// few new pixels at a frame.
const BLOCK: u16 = 64;

/// The pixels of a window's base, in blocks that are drawn when needed.
#[derive(Debug)]
pub(super) struct Under {
    picture: Picture,
    /// Whether each block, row after row, holds what the base shows.
    pub(super) drawn: Vec<bool>,
    /// The blocks in a row.
    across: usize,
}

impl Under {
    /// None of a `size` base's pixels, in memory of `pool`.
    pub(super) fn new((width, height): (u16, u16), pool: &mut Pool) -> Under {
        let across = usize::from(width.div_ceil(BLOCK));
        let down = usize::from(height.div_ceil(BLOCK));
        Under { picture: pool.take(width, height), drawn: vec![false; across * down], across }
    }

    /// Its memory, for the pool.
    pub(super) fn into_picture(self) -> Picture {
        self.picture
    }

    pub(super) fn bytes(&self) -> usize {
        self.picture.capacity()
    }

    /// The base changed within `rect`.
    pub(super) fn forget(&mut self, rect: PixelRect) {
        for block in blocks(rect, self.across) {
            if let Some(drawn) = self.drawn.get_mut(block) {
                *drawn = false;
            }
        }
    }

    /// Draws the blocks of `base` that a draw of `damage` needs and that are
    /// not drawn yet.
    pub(super) fn draw(
        &mut self,
        base: &Scene,
        damage: &[PixelRect],
        renderer: &Renderer,
        workers: &dyn TileWorkers,
    ) {
        let mut missing = Vec::new();
        let needed = replaced(damage, self.picture.width(), self.picture.height());
        for block in needed.iter().flat_map(|rect| blocks(*rect, self.across)) {
            if let Some(drawn) = self.drawn.get_mut(block).filter(|drawn| !**drawn) {
                *drawn = true;
                missing.push(self.area(block));
            }
        }
        let Some(mut pixels) = self.picture.pixels() else { return };
        let content = Content::Scene { scene: base, at: (0, 0) };
        let piece = Piece { content, clip: None, opacity: 1.0 };
        renderer.draw_stack(&[piece], &mut pixels, &missing, workers);
    }

    /// What a frame draws in the base's place.
    pub(super) fn piece(&self) -> Piece<'_> {
        let content = Content::Picture { picture: &self.picture, transform: Transform::identity() };
        Piece { content, clip: None, opacity: 1.0 }
    }

    /// The pixels of the block numbered `block`, which at the right and at
    /// the bottom may be fewer than a whole one's.
    fn area(&self, block: usize) -> PixelRect {
        let at = |nth: usize| (nth as i64) * i64::from(BLOCK);
        let (x, y) = (at(block % self.across), at(block / self.across));
        let (right, bottom) = (x + i64::from(BLOCK), y + i64::from(BLOCK));
        let (width, height) = (self.picture.width(), self.picture.height());
        PixelRect::spanning(x, y, right.min(width.into()), bottom.min(height.into()))
    }
}

/// The numbers of the blocks that `rect` meets, `across` to a row.
fn blocks(rect: PixelRect, across: usize) -> impl Iterator<Item = usize> {
    let block = |edge: u32| edge as usize / usize::from(BLOCK);
    let past = |edge: u32| (edge as usize).div_ceil(usize::from(BLOCK));
    let columns = block(rect.x.into())..past(rect.right()).min(across);
    let rows = block(rect.y.into())..past(rect.bottom());
    let rows = if rect.is_empty() { 0..0 } else { rows };
    rows.flat_map(move |row| columns.clone().map(move |column| row * across + column))
}
