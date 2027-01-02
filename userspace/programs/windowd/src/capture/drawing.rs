// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A capture's picture as it was last drawn. What it was drawn from is kept
//! so that only what changed is drawn again, and so that a picture in which
//! nothing did is known as that before anything is drawn.
//!
//! It is drawn into the memory that the app reads ([`Memory`]), at a place
//! that the app has no frame in, and into no other: a capture of a screen
//! costs its frames and nothing beside them.

use std::error::Error;
use std::os::fd::OwnedFd;

use smithay::backend::renderer::Color32F;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::pixman::PixmanRenderer;
use smithay::utils::{Physical, Rectangle, Size, Transform};
use window_frame::{Rect, Zoom};

use super::CHANGED_MOST;
use super::memory::{Memory, bytes_of};
use crate::scene::Piece;
use crate::scene::leave_out::LeaveOut;
use crate::screen_picture::taking::{Over, clear_corners, draw_part, lay};

/// Which pixels a picture has, of what its pieces lie on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plane {
    /// The pixels.
    pub seen: Rectangle<i32, Physical>,
    /// How many of them a point is across.
    pub zoom: Zoom,
    /// What lies under everything.
    pub ground: Color32F,
    /// The radius of the round corners outside which the picture is clear, or
    /// 0.
    pub radius: i32,
}

/// The pointer as it is drawn over a picture, or else where it is in it.
pub type Pointed = (Option<Over>, Option<(i32, i32)>);

/// The areas of a picture that changed since it was last drawn, no more than
/// [`CHANGED_MOST`], or none if it is the same.
pub type Changed = Option<Vec<Rectangle<i32, Physical>>>;

/// The picture of a capture.
#[derive(Debug, Default)]
pub struct Drawing {
    /// What it is of, and what of that was drawn.
    of: Option<(Plane, OutputDamageTracker)>,
    pointed: Pointed,
    memory: Option<Memory>,
    /// What the app is to be given of that, until it is.
    given: Option<OwnedFd>,
    /// What was left out of it, which is kept so that a plate is the same one
    /// in the next frame.
    pub leaves: Option<LeaveOut>,
}

/// A frame as its app is told of it.
#[derive(Debug)]
pub struct Frame {
    /// The memory it is in and how many bytes that has, if the app has not
    /// been given that.
    pub memory: Option<(OwnedFd, usize)>,
    /// Where it begins there.
    pub offset: usize,
    /// How wide and how high it is.
    pub size: Size<i32, Physical>,
    /// Where the pointer is in it, if that is wanted beside it.
    pub pointer: Option<(i32, i32)>,
}

fn box_of(at: Rect) -> Rectangle<i32, Physical> {
    Rectangle::new((at.x, at.y).into(), (at.w, at.h).into())
}

impl Drawing {
    /// How many bytes its frames have.
    pub fn len(&self) -> usize {
        self.memory.as_ref().map_or(0, Memory::len)
    }

    /// Whether there is a place for its next frame.
    pub fn is_free(&self) -> bool {
        self.memory.as_ref().is_none_or(Memory::is_free)
    }

    /// The app gave the frame `number` back.
    pub fn release(&mut self, number: u32) {
        if let Some(memory) = &mut self.memory {
            memory.release(number);
        }
    }

    /// The app is given the picture as the frame `number`. None before it was
    /// drawn.
    pub fn give(&mut self, number: u32) -> Option<Frame> {
        let (size, memory) = (self.of.as_ref()?.0.seen.size, self.memory.as_mut()?);
        Some(Frame {
            memory: self.given.take().map(|given| (given, memory.len())),
            offset: memory.give(number, size),
            size,
            pointer: self.pointed.1,
        })
    }

    /// Has its frames have room for `bytes` bytes each, and no more than
    /// `most` together.
    fn make_room(&mut self, bytes: usize, most: usize) -> Result<(), Box<dyn Error>> {
        let before = self.memory.as_ref().map_or(0, Memory::room);
        if self.memory.is_none() || bytes > before {
            let room = Memory::room_for(bytes, before, most);
            let room = room.ok_or("its frames take more memory than the captures may")?;
            let (memory, given) = Memory::new(room)?;
            (self.memory, self.given) = (Some(memory), Some(given));
        }
        Ok(())
    }

    /// Has it be `plane` of what `pieces` draw, from the front to the back,
    /// with the pointer as `pointed` has it: what of the picture changed. Its
    /// frames take `most` bytes at the most.
    ///
    /// # Errors
    ///
    /// What the renderer fails with, as when a program cut its pixels short,
    /// or what the memory does. All of it is drawn the next time then.
    pub fn renew(
        &mut self,
        renderer: &mut PixmanRenderer,
        pieces: &[Piece],
        plane: Plane,
        (pointed, most): (Pointed, usize),
    ) -> Result<Changed, Box<dyn Error>> {
        let Plane { seen, zoom, ground, radius } = plane;
        // A failure on the way leaves none, so that all is drawn anew.
        let kept = self.of.take().filter(|(of, _)| *of == plane);
        let fresh = kept.is_none();
        let mut tracker = kept.map_or_else(
            || {
                let all = (seen.loc + seen.size.to_point()).to_size();
                OutputDamageTracker::new(all, zoom.number(), Transform::Normal)
            },
            |(_, tracker)| tracker,
        );
        let damage = tracker.damage_output(1, pieces)?.0;
        let mut parts: Vec<_> =
            damage.into_iter().flatten().filter_map(|part| part.intersection(seen)).collect();
        let moved = pointed.0 != self.pointed.0;
        if !fresh && parts.is_empty() && pointed == self.pointed {
            self.of = Some((plane, tracker));
            return Ok(None);
        }
        let whole = Rectangle::from_size(seen.size);
        for part in &mut parts {
            part.loc -= seen.loc;
        }
        // A corner is cleared of what lies outside it, so it is drawn first
        // whenever anything is.
        let radius = radius.min(seen.size.w / 2).min(seen.size.h / 2);
        if radius > 0 && (moved || !parts.is_empty()) {
            let (right, bottom) = (seen.size.w - radius, seen.size.h - radius);
            let corners = [(0, 0), (right, 0), (0, bottom), (right, bottom)];
            parts.extend(corners.map(|at| Rectangle::new(at.into(), (radius, radius).into())));
        }
        // As is what the pointer lies over.
        let boxes = [&self.pointed.0, &pointed.0].map(|over| over.as_ref().map(|it| box_of(it.at)));
        let overlaps = |at: &Rectangle<i32, Physical>| parts.iter().any(|part| part.overlaps(*at));
        if moved || boxes.iter().flatten().any(overlaps) {
            let under = boxes.iter().flatten().filter_map(|at| at.intersection(whole));
            parts.extend(under.collect::<Vec<_>>());
        }
        if fresh || parts.len() > CHANGED_MOST || parts.contains(&whole) {
            parts = vec![whole];
        }
        self.make_room(bytes_of(seen.size), most)?;
        let next = self.memory.as_mut().and_then(|memory| memory.next(seen.size, &parts));
        let bytes = next.ok_or("its app has every frame")?;
        for part in &parts {
            let part = Rectangle::new(part.loc + seen.loc, part.size);
            draw_part(renderer, pieces, (zoom, ground), (seen, part), bytes)?;
        }
        if radius > 0 && !parts.is_empty() {
            clear_corners(bytes, Rect::new(0, 0, seen.size.w, seen.size.h), radius);
        }
        // Where nothing under it was drawn, it is there from before.
        if let Some(over) = &pointed.0
            && parts.iter().any(|part| part.overlaps(box_of(over.at)))
        {
            lay(bytes, seen.size.into(), over.at, &over.pixels);
        }
        self.pointed = pointed;
        self.of = Some((plane, tracker));
        Ok(Some(parts))
    }
}
