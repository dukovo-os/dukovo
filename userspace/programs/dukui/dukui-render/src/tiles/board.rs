// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What one thread draws the parts of a tile on: the renderer's context,
//! which gathers shapes and draws them all at once, and the parts' pixels,
//! which sprites are laid straight onto.
//!
//! The two take turns as few times as the order of drawing allows. Shapes
//! wait in the context until a sprite lies over one of them, or until the
//! tile is done; a sprite that touches none of those that wait goes onto
//! the pixels at once, as nothing tells which of the two came first. A shape
//! is given to the context once, however many parts it reaches into.
//!
//! For each rectangle that the context draws it goes through all of its
//! shapes. A tile of which many small parts change, as a game's does, thus
//! takes them together: the parts are brought into one picture of the tile,
//! the context draws over that, and each part takes its pixels back.
//!
//! Turns leave no trace in the pixels: the context goes on from those drawn
//! so far with the same whole numbers it would have had itself. A group that
//! blends with what is beneath it is the exception, as the context blends it
//! only with its own shapes. Where a draw has one, the context first takes
//! the pixels drawn so far back as a picture.

use std::sync::Arc;

use vello_common::color::{AlphaColor, Srgb};
use vello_common::fearless_simd::Level;
use vello_common::kurbo::Rect;
use vello_common::pixmap::{Pixmap, PixmapMut};
use vello_cpu::{RasterizerSettings, RenderContext, RenderMode, Resources, TargetInit};

use super::{paint_pixels, sprites, translate};
use crate::scene::{Bounds, Posed};

/// The most parts that the context draws one after another: more cost more
/// time than to bring them into one picture and back.
const ONE_AFTER_ANOTHER: usize = 2;

/// A context and the pixels it draws. What is given to it is in the pixels
/// of a space that [`Board::place`] puts it in.
pub(super) struct Board<'a> {
    context: &'a mut RenderContext,
    resources: &'a mut Resources,
    /// The pixels of each part, one part after another and each row after
    /// row, red first.
    pixels: &'a mut [u8],
    /// The parts, in the context's pixels.
    parts: Vec<Bounds>,
    /// The pixels in which many parts are drawn together.
    together: &'a mut Vec<u8>,
    level: Level,
    /// Whether a group may blend with what is beneath it, other than by
    /// covering it.
    blends: bool,
    /// Where the context's top left is in the space drawn in now.
    origin: (i32, i32),
    /// Whether the pixels hold anything yet: until then they are whatever
    /// was drawn with them before.
    begun: bool,
    /// Whether the context has still to take back the pixels drawn so far.
    behind: bool,
    /// The context's pixels that the shapes waiting in it can touch.
    waiting: Vec<Bounds>,
    /// The clips open in the context, each of whole pixels, and the origin
    /// it was given at.
    clips: Vec<(Rect, (i32, i32))>,
    /// How many groups are open that the context draws as one, which leave
    /// no pixels to lay a sprite onto before they end.
    groups: usize,
}

impl<'a> Board<'a> {
    /// A board that draws `parts` of the context's pixels into `pixels`,
    /// which has four bytes for each pixel of them; many of them are drawn in
    /// `together`, whatever it holds. `blends` tells whether
    /// a group may blend with what is beneath it, other than by covering it.
    pub(super) fn new(
        context: &'a mut RenderContext,
        resources: &'a mut Resources,
        (pixels, parts, together): (&'a mut [u8], Vec<Bounds>, &'a mut Vec<u8>),
        level: Level,
        blends: bool,
    ) -> Board<'a> {
        Board {
            context,
            resources,
            pixels,
            parts,
            together,
            level,
            blends,
            origin: (0, 0),
            begun: false,
            behind: false,
            waiting: Vec::new(),
            clips: Vec::new(),
            groups: 0,
        }
    }

    /// Draws what follows in a space in which the context's top left is
    /// `origin`.
    pub(super) fn place(&mut self, origin: (i32, i32)) {
        self.origin = origin;
        self.context.set_transform(translate(origin.0, origin.1));
    }

    /// Where the context's top left is in the space drawn in now.
    pub(super) fn origin(&self) -> (i32, i32) {
        self.origin
    }

    /// Has the context draw a shape that touches no pixels outside `bounds`.
    pub(super) fn draw(&mut self, bounds: Bounds, draw: impl FnOnce(&mut RenderContext)) {
        self.catch_up();
        draw(self.context);
        self.waiting.push(bounds.shifted(-self.origin.0, -self.origin.1));
    }

    /// Cuts what follows to `clip`, whose sides lie on those of pixels.
    pub(super) fn push_clip(&mut self, clip: Rect) {
        self.context.push_clip_rect(&clip);
        self.clips.push((clip, self.origin));
    }

    /// Ends the innermost clip.
    pub(super) fn pop_clip(&mut self) {
        self.context.pop_clip();
        self.clips.pop();
    }

    /// Begins what the context draws as one, such as a layer.
    pub(super) fn begin_group(&mut self, begin: impl FnOnce(&mut RenderContext)) {
        self.catch_up();
        begin(self.context);
        self.groups += 1;
    }

    /// Ends the innermost of what [`Board::begin_group`] began.
    pub(super) fn end_group(&mut self, end: impl FnOnce(&mut RenderContext)) {
        end(self.context);
        self.groups -= 1;
    }

    /// Whether a sprite can go straight onto the pixels: in a group, it was
    /// drawn apart.
    pub(super) fn lays(&self) -> bool {
        self.groups == 0
    }

    /// Lays a sprite, which touches no pixels outside `bounds`, onto the
    /// pixels.
    pub(super) fn lay(&mut self, posed: &Posed, bounds: Bounds) {
        debug_assert!(self.lays(), "a sprite in a group is drawn apart");
        let clips = self.clips.iter();
        let clips = clips.map(|(clip, origin)| whole(*clip).shifted(-origin.0, -origin.1));
        let origin = self.origin;
        let touched = clips.fold(bounds.shifted(-origin.0, -origin.1), Bounds::intersect);
        if !self.parts.iter().any(|part| part.meets(touched)) {
            return;
        }
        let around = |bounds: Bounds| bounds.shifted(origin.0, origin.1);
        let hides = |part: &Bounds| {
            part.intersect(touched) == *part && sprites::covers(posed, around(*part), self.level)
        };
        if self.parts.iter().all(hides) {
            // Nothing drawn so far shows.
            self.empty();
        } else if self.waiting.iter().any(|bounds| self.blends || bounds.meets(touched)) {
            self.render();
            self.empty();
        } else if !self.begun {
            self.pixels.fill(0);
        }
        (self.begun, self.behind) = (true, self.blends);
        let mut left = &mut *self.pixels;
        for part in &self.parts {
            let (pixels, _) = split(&mut left, *part).as_chunks_mut();
            if part.meets(touched) {
                let part = (around(*part), pixels);
                sprites::lay((posed, bounds), around(touched), part, self.level);
            }
        }
    }

    /// Draws all that waits, and leaves the context empty: a spare context
    /// then holds no picture it drew, which a layer draws into again, and
    /// gives its memory to the pool, only while nothing else holds it.
    pub(super) fn finish(&mut self) {
        debug_assert!(self.clips.is_empty() && self.groups == 0, "each ends before its tile does");
        if !self.begun || !self.waiting.is_empty() {
            self.render();
        }
        self.context.reset();
    }

    /// Has the context take back the pixels drawn so far, where it blends
    /// with them. Nothing waits in it, and no group is open.
    fn catch_up(&mut self) {
        if !std::mem::take(&mut self.behind) {
            return;
        }
        self.context.reset();
        let mut left = &mut *self.pixels;
        for part in &self.parts {
            let pixels = split(&mut left, *part);
            let mut pixmap = Pixmap::new(side(part.width()), side(part.height()));
            pixmap.data_as_u8_slice_mut().copy_from_slice(pixels);
            paint_pixels(self.context, &Arc::new(pixmap), (part.x0, part.y0));
        }
        self.reopen();
    }

    /// Drops all that waits in the context, with the clips open as they were.
    fn empty(&mut self) {
        self.context.reset();
        self.waiting.clear();
        self.reopen();
    }

    /// Opens the clips again in a context that was reset.
    fn reopen(&mut self) {
        for (clip, origin) in &self.clips {
            self.context.set_transform(translate(origin.0, origin.1));
            self.context.push_clip_rect(clip);
        }
        self.place(self.origin);
    }

    /// Has the context draw its shapes over the pixels, with the 8-bit
    /// pipeline, and leaves them in it. No group is open.
    fn render(&mut self) {
        self.clips.iter().for_each(|_| self.context.pop_clip());
        // Where groups blend, the context has the pixels as its first shape.
        let target_init = if self.begun && !self.blends {
            TargetInit::SrcOver
        } else {
            TargetInit::Clear(AlphaColor::<Srgb>::TRANSPARENT)
        };
        let begun = self.begun;
        let waiting = &self.waiting;
        let draws = |part: &Bounds| !begun || waiting.iter().any(|bounds| bounds.meets(*part));
        let mut draw = |area: Bounds, pixels: &mut [u8]| {
            let pixels = PixmapMut::new(side(area.width()), side(area.height()), pixels)
                .expect("an area's pixels are as many as its width times its height");
            let settings = RasterizerSettings {
                render_mode: RenderMode::OptimizeSpeed,
                offset: (-area.x0, -area.y0),
                target_init,
                ..Default::default()
            };
            self.context.render_with(pixels, self.resources, settings);
        };
        if self.parts.iter().filter(|part| draws(part)).count() <= ONE_AFTER_ANOTHER {
            let mut left = &mut *self.pixels;
            for part in &self.parts {
                let pixels = split(&mut left, *part);
                if draws(part) {
                    draw(*part, pixels);
                }
            }
        } else {
            let drawn = self.parts.iter().filter(|part| draws(part));
            let all = drawn.fold(Bounds::EMPTY, |all, part| all.union(*part));
            let bytes = bytes_of(all);
            if self.together.len() < bytes {
                self.together.resize(bytes, 0);
            }
            let together = &mut self.together[..bytes];
            let mut left = &mut *self.pixels;
            for part in &self.parts {
                let pixels = split(&mut left, *part);
                if begun && draws(part) {
                    let rows = rows_of(together, all, *part);
                    rows.zip(rows_in(pixels, *part))
                        .for_each(|(to, from)| to.copy_from_slice(from));
                }
            }
            draw(all, together);
            let mut left = &mut *self.pixels;
            for part in &self.parts {
                let pixels = split(&mut left, *part);
                if draws(part) {
                    let rows = rows_of(together, all, *part);
                    rows.zip(rows_in(pixels, *part))
                        .for_each(|(from, to)| to.copy_from_slice(from));
                }
            }
        }
        self.begun = true;
    }
}

/// The length of a part's side as the renderer has it.
fn side(length: u32) -> u16 {
    u16::try_from(length).expect("a part is no larger than a context")
}

/// The bytes of `part`, which come first in `left`, taken from it.
fn split<'p>(left: &mut &'p mut [u8], part: Bounds) -> &'p mut [u8] {
    left.split_off_mut(..bytes_of(part)).expect("a board has the bytes of each of its parts")
}

/// The bytes that the pixels of `area` take.
fn bytes_of(area: Bounds) -> usize {
    let bytes = u64::from(area.width()) * u64::from(area.height()) * 4;
    usize::try_from(bytes).unwrap_or(usize::MAX)
}

/// The rows of `part` in its own pixels.
fn rows_in(pixels: &mut [u8], part: Bounds) -> impl Iterator<Item = &mut [u8]> {
    pixels.chunks_exact_mut(usize::from(side(part.width())) * 4)
}

/// The rows of `part` in the pixels of `all`, which holds it.
fn rows_of(pixels: &mut [u8], all: Bounds, part: Bounds) -> impl Iterator<Item = &mut [u8]> {
    let (above, before) = (side(part.y0.abs_diff(all.y0)), side(part.x0.abs_diff(all.x0)));
    let (from, to) = (usize::from(before) * 4, usize::from(side(part.width())) * 4);
    let rows = rows_in(pixels, all).skip(usize::from(above));
    rows.take(usize::from(side(part.height()))).map(move |row| &mut row[from..][..to])
}

/// The pixels of a clip, whose sides lie on theirs.
fn whole(clip: Rect) -> Bounds {
    // One pixel more on each side is what `around` adds for smooth edges.
    Bounds::around(clip).grown(-1)
}
