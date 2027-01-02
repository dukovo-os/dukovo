// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The picture of a stage: its windows over the wallpaper, as windowd
//! draws a screen.
//!
//! What changed is drawn again and nothing else. A picture is made in two
//! passes over the windows, from back to front. The first says what is
//! drawn again: where a window drew, came, went or moved, and the frames
//! that are another. A frame of glass shows what lies beneath it, blurred,
//! so it is drawn again when anything within the blur's reach is, and then
//! all of what it is made from is composed first. The second pass draws
//! each layer within that region, where the frames of glass read what is
//! under them from the picture itself.

use std::fmt;

use dukui_platform::{Rect as Changed, WindowId};
use window_frame::letters::{Fixed, Fonts, Letters};
use window_frame::{Rect, theme};

use crate::desk::{Desk, Dress};
use crate::icon::{Icons, Kit};
use crate::region::Region;
use crate::server::{Server, now};
use crate::wallpaper;
use framed::Framed;

mod framed;

/// A window's own pixels, or a part of its frame, that is laid over the
/// picture: where it lies there, and its premultiplied rows.
pub(crate) struct Layer<'a> {
    pub(crate) rect: Rect,
    pub(crate) pixels: &'a [u8],
    pub(crate) stride: usize,
}

/// The composed picture.
#[derive(Debug)]
pub struct Picture<'a> {
    /// Its width in pixels.
    pub width: u32,
    /// Its height in pixels.
    pub height: u32,
    /// Its rows, with nothing between them: BGRA in native-endian words,
    /// every pixel covering all.
    pub pixels: &'a [u32],
    /// What is another than in the last picture. The rectangles do not
    /// overlap.
    pub changed: Vec<Changed>,
}

/// Composes the pictures of a stage. It stays on the thread it was made on,
/// since it keeps the letters the titles are written in.
pub struct Painter {
    desk: Desk,
    letters: Box<dyn Letters>,
    icons: Icons,
    size: (i32, i32),
    /// The wallpaper alone, and the picture.
    ground: Vec<u32>,
    pixels: Vec<u32>,
    scheme: Option<dukui_platform::Scheme>,
    /// All of the picture is composed next, whatever changed.
    whole: bool,
    /// The windows of the last picture, from back to front.
    framed: Vec<(WindowId, Framed)>,
}

impl fmt::Debug for Painter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Painter").field("size", &self.size).finish_non_exhaustive()
    }
}

impl Painter {
    /// A painter of what `desk` is the desk of, whose frames are drawn with
    /// `kit`.
    #[must_use]
    pub fn new(desk: &Desk, kit: &Kit) -> Painter {
        let named = theme::Source::built_in().fonts();
        let letters: Box<dyn Letters> =
            match kit.fonts().map(|folder| Fonts::load(&[folder], &named)) {
                Some(Ok(fonts)) => Box::new(fonts),
                Some(Err(_)) | None => Box::new(Fixed::new()),
            };
        Painter {
            desk: desk.clone(),
            letters,
            icons: Icons::new(kit.clone()),
            size: (0, 0),
            ground: Vec::new(),
            pixels: Vec::new(),
            scheme: None,
            whole: true,
            framed: Vec::new(),
        }
    }

    /// Composes what changed since the last picture, and gives the picture;
    /// none if nothing did. The app may draw its next frames from now on.
    pub fn paint(&mut self) -> Option<Picture<'_>> {
        let shared = std::sync::Arc::clone(&self.desk.shared);
        let changed = shared.with(|server| {
            if !server.take_stale() {
                return None;
            }
            let changed = self.compose(server);
            server.painted(now());
            Some(changed)
        })?;
        let side = |length: i32| length.max(0).unsigned_abs();
        let changed = changed
            .rects()
            .iter()
            .map(|rect| Changed {
                x: side(rect.x),
                y: side(rect.y),
                width: side(rect.w),
                height: side(rect.h),
            })
            .collect();
        let (width, height) = (side(self.size.0), side(self.size.1));
        Some(Picture { width, height, pixels: &self.pixels, changed })
    }

    /// The last picture again, all of it changed: for a window of the
    /// developer's system that lost what it showed.
    #[must_use]
    pub fn again(&self) -> Picture<'_> {
        let side = |length: i32| length.max(0).unsigned_abs();
        let (width, height) = (side(self.size.0), side(self.size.1));
        let changed = vec![Changed { x: 0, y: 0, width, height }];
        Picture { width, height, pixels: &self.pixels, changed }
    }

    /// Draws again what changed, and gives where.
    fn compose(&mut self, server: &Server) -> Region {
        let mut changed = self.lay_ground(server);
        let mut before = std::mem::take(&mut self.framed);
        let stack = server.stack();
        // Windows that changed places among each other are drawn again.
        let stayed = before.iter().map(|(id, _)| id).filter(|id| stack.contains(id));
        let turned = stayed.ne(stack.iter().filter(|id| before.iter().any(|(had, _)| had == *id)));
        for (id, framed) in &before {
            if turned || !stack.contains(id) {
                changed.add(framed.bounds());
            }
        }
        let mut now: Vec<(WindowId, Framed)> = Vec::with_capacity(stack.len());
        // All that is composed: what changed, and what is under the frames
        // of glass that are drawn again.
        let mut composed = changed.clone();
        for id in stack {
            let kept = before.iter().position(|(other, _)| *other == id);
            let kept = kept.map(|at| before.swap_remove(at).1);
            let icon = self.icons.of(server.windows[&id].icon.as_deref(), server.icon_side(id));
            let framed = Framed::next(server, (id, icon), kept, &mut changed, &mut composed);
            now.push((id, framed));
        }
        composed.add_all(&changed);
        composed.cut_to(&self.all());
        self.cover(&composed);
        for (id, framed) in &mut now {
            if let Some(content) = &server.windows[id].content {
                framed.draw(&*self.letters, &self.pixels, self.size.0);
                framed.lay(server, content, (&mut self.pixels, self.size.0), &composed);
            }
        }
        self.framed = now;
        composed
    }

    fn all(&self) -> Rect {
        Rect::new(0, 0, self.size.0, self.size.1)
    }

    /// Has the wallpaper be the room's, and gives what of the picture that
    /// changes: all or nothing.
    fn lay_ground(&mut self, server: &Server) -> Region {
        let (size, scheme) = (server.room_pixels(), server.dressing.scheme);
        let mut changed = Region::default();
        if size == self.size && self.scheme == Some(scheme) {
            if std::mem::take(&mut self.whole) {
                changed.add(self.all());
            }
            return changed;
        }
        self.whole = false;
        let (width, height) = (size.0.max(1) as usize, size.1.max(1) as usize);
        self.ground = match server.dress() {
            Dress::Dukovo => wallpaper::pixels(scheme, width, height),
            Dress::Bare => Vec::new(),
        };
        self.pixels = vec![0xff00_0000; width * height];
        (self.size, self.scheme) = (size, Some(scheme));
        changed.add(self.all());
        changed
    }

    /// Lays the wallpaper over all that is composed. With no dress there is
    /// none, and black shows until the app draws.
    fn cover(&mut self, composed: &Region) {
        let width = self.size.0 as usize;
        for rect in composed.rects() {
            let across = rect.x as usize..rect.right() as usize;
            for y in rect.y as usize..rect.bottom() as usize {
                let row = y * width + across.start..y * width + across.end;
                match self.ground.get(row.clone()) {
                    Some(ground) => self.pixels[row].copy_from_slice(ground),
                    None => self.pixels[row].fill(0xff00_0000),
                }
            }
        }
    }
}

impl Layer<'_> {
    /// Lays the layer over the picture, whose rows are `width` pixels long,
    /// where it lies in `composed` and in `within`.
    pub(crate) fn over(
        &self,
        (picture, width): (&mut [u32], i32),
        composed: &Region,
        within: &Rect,
    ) {
        let within = within.shared(&self.rect);
        for part in composed.rects() {
            let part = part.shared(&within);
            if part.is_empty() {
                continue;
            }
            for y in part.y..part.bottom() {
                let from = (y - self.rect.y) as usize * self.stride
                    + (part.x - self.rect.x) as usize * PIXEL;
                let to = y as usize * width as usize + part.x as usize;
                let length = part.w as usize;
                let source = self.pixels[from..from + length * PIXEL].as_chunks::<PIXEL>().0;
                for (to, from) in picture[to..to + length].iter_mut().zip(source) {
                    *to = laid(u32::from_ne_bytes(*from), *to);
                }
            }
        }
    }
}

/// The bytes of a pixel.
const PIXEL: usize = dukui_platform::present::PIXEL;

/// The premultiplied pixel `over` laid over `under`, which covers all.
fn laid(over: u32, under: u32) -> u32 {
    match over >> 24 {
        255 => over,
        0 if over == 0 => under,
        cover => {
            let through = 255 - cover;
            // Two channels at a time, each with a byte free above it, and
            // the share of what is under to the nearest 255th.
            let share = |pair: u32| {
                let pair = pair * through + 0x0080_0080;
                ((pair + (pair >> 8 & 0x00ff_00ff)) >> 8) & 0x00ff_00ff
            };
            let low = share(under & 0x00ff_00ff);
            let high = share(under >> 8 & 0x00ff_00ff);
            let sum = |one: u32, other: u32| {
                let sum = one + other;
                // A channel past its end, as of a glow, is full.
                let past = (sum >> 8 & 0x0001_0001) * 0xff;
                (sum | past) & 0x00ff_00ff
            };
            sum(over & 0x00ff_00ff, low) | sum(over >> 8 & 0x00ff_00ff, high) << 8
        }
    }
}

#[cfg(test)]
mod tests;
