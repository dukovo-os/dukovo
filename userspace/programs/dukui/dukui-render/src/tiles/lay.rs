// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Laying pixels into the target: a tile's own in the target's order, and
//! over them the pictures that lie on top of all else (section 35.4).
//!
//! A picture that lies on whole pixels, neither faded nor in a group, over
//! which nothing else is drawn in a tile, needs no renderer: each of its
//! pixels goes over the target's own. Most of a scrolling list's picture is
//! clear, and is passed over. The arithmetic is the renderer's, which only
//! the four pixels at a picture's sides may round another way, and a tile's
//! pictures are laid or not whatever part of it is drawn: its bytes still
//! depend only on the stack and where the tile is.

use vello_common::fearless_simd::{Level, Simd as _, dispatch};

use super::stack::{Content, Piece, whole_offset};
use super::{Order, Part, TILE, rows_in};
use crate::scene::Bounds;

/// How many of the last pieces of `stack` are pictures that are laid over
/// the finished pixels of the tile whose top left is `tile`, or do not touch
/// it; `bounds` has what each piece can touch.
pub(super) fn on_top(stack: &[Piece<'_>], bounds: &[Bounds], tile: (u16, u16)) -> usize {
    let (left, top) = (i32::from(tile.0), i32::from(tile.1));
    let side = i32::from(TILE);
    let tile = Bounds { x0: left, y0: top, x1: left + side, y1: top + side };
    // A group's members are its own, so none is laid by itself.
    let mut grouped = 0;
    for (at, piece) in stack.iter().enumerate() {
        if let Content::Group { members } = piece.content {
            grouped = grouped.max(at + 1 + members);
        }
    }
    let loose = stack.iter().zip(bounds).skip(grouped).rev();
    loose.take_while(|(piece, bounds)| !bounds.meets(tile) || is_laid(piece)).count()
}

/// Whether `piece` is a picture whose pixels lie on the target's.
fn is_laid(piece: &Piece<'_>) -> bool {
    piece.opacity >= 1.0
        && matches!(&piece.content, Content::Picture { transform, .. }
            if whole_offset(*transform).is_some())
}

/// Lays `piece`, one of those [`on_top`] counts, over the pixels of `part`
/// in its band, which starts at the tile's top row and holds `order`.
pub(super) fn lay(
    piece: &Piece<'_>,
    bounds: Bounds,
    part: &Part,
    (band, stride): (&mut [u8], usize),
    order: Order,
    level: Level,
) {
    let Content::Picture { picture, transform } = piece.content else { return };
    let Some((right, down)) = whole_offset(transform) else { return };
    let (across, high) = (i32::from(picture.width()), i32::from(picture.height()));
    let lies = Bounds { x0: right, y0: down, x1: right + across, y1: down + high };
    // What the piece can touch is cut to its clip, and is a pixel wider than
    // the picture.
    let shown = part.bounds().intersect(bounds).intersect(lies);
    if shown.is_empty() {
        return;
    }
    let index = |at: i32| usize::try_from(at).unwrap_or(0);
    let columns = index(shown.x0) * 4..index(shown.x1) * 4;
    let from = index(shown.x0 - right) * 4..index(shown.x1 - right) * 4;
    let width = usize::from(picture.width()) * 4;
    let top = i32::from(part.tile.1);
    let rows = band.chunks_mut(stride).skip(index(shown.y0 - top));
    let pixels = picture.data().chunks_exact(width).skip(index(shown.y0 - down));
    let rows = rows.zip(pixels).take(index(shown.y1 - shown.y0));
    dispatch!(level, simd => simd.vectorize(
        #[inline(always)]
        || {
            for (row, pixels) in rows {
                over(&mut row[columns.clone()], &pixels[from.clone()], order);
            }
        }
    ));
}

/// Copies the pixels of `part`, row after row in `drawn`, into its band,
/// which starts at the tile's top row, in `order`. Only here and in [`lay`]
/// are red and blue swapped, after everything that draws in the renderer's
/// order, LCD text's stripes included.
pub(super) fn copy(
    part: &Part,
    drawn: &[u8],
    (band, stride): (&mut [u8], usize),
    order: Order,
    level: Level,
) {
    let row_bytes = usize::from(part.area.width) * 4;
    let rows = rows_in(part, band, stride).zip(drawn.chunks_exact(row_bytes));
    dispatch!(level, simd => simd.vectorize(
        #[inline(always)]
        || {
            for (to, from) in rows {
                match order {
                    Order::Rgba => to.copy_from_slice(from),
                    Order::Bgra => {
                        let pixels = to.as_chunks_mut().0.iter_mut().zip(from.as_chunks().0);
                        for (to, from) in pixels {
                            *to = swapped(u32::from_le_bytes(*from)).to_le_bytes();
                        }
                    }
                }
            }
        }
    ));
}

/// `pixel` with its first and third bytes, red and blue, changed about.
#[inline(always)]
fn swapped(pixel: u32) -> u32 {
    pixel & 0xff00_ff00 | pixel >> 16 & 0xff | (pixel & 0xff) << 16
}

/// How many pixels are looked at together.
const TOGETHER: usize = 8;

/// Puts the pixels `from`, in the renderer's order, over those of `to`, in
/// `order`.
#[inline(always)]
fn over(to: &mut [u8], from: &[u8], order: Order) {
    let (to, to_rest) = to.as_chunks_mut::<{ TOGETHER * 4 }>();
    let (from, from_rest) = from.as_chunks::<{ TOGETHER * 4 }>();
    for (to, from) in to.iter_mut().zip(from) {
        if *from != [0; TOGETHER * 4] {
            pixels_over(to, from, order);
        }
    }
    pixels_over(to_rest, from_rest, order);
}

#[inline(always)]
fn pixels_over(to: &mut [u8], from: &[u8], order: Order) {
    for (to, from) in to.as_chunks_mut().0.iter_mut().zip(from.as_chunks().0) {
        let from = u32::from_le_bytes(*from);
        let from = if order == Order::Bgra { swapped(from) } else { from };
        *to = one_over(u32::from_le_bytes(*to), from).to_le_bytes();
    }
}

/// `over` over `under`, both premultiplied, as the renderer composites them:
/// each channel of `under` by what `over` leaves of it, divided by 255 by
/// adding 255 and dropping the lowest byte, and `over`'s channel added.
#[inline(always)]
pub(super) fn one_over(under: u32, over: u32) -> u32 {
    /// Every other byte.
    const EVEN: u32 = 0x00ff_00ff;
    const HIGH: u32 = 0x8080_8080;
    let left = 255 - (over >> 24);
    let even = ((under & EVEN) * left + EVEN) >> 8 & EVEN;
    let odd = ((under >> 8 & EVEN) * left + EVEN) & !EVEN;
    let under = even | odd;
    // Byte by byte: a channel that goes past 255 wraps, as the renderer's
    // does, and leaves the one beside it alone.
    ((under & !HIGH) + (over & !HIGH)) ^ ((under ^ over) & HIGH)
}
