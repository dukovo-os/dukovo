// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The parts of a panel that desktopd has left out of pictures: the
//! notifications, of what others are given, and the keys of the keyboard on
//! the screen while a password is typed (`leave_out`, ADR 1274).
//!
//! desktopd names a box of the panel's surface and when it is left out
//! ([`When`]). A picture has a plate there ([`crate::scene::leave_out`]), and
//! the screen itself shows the panel as it is. The boxes are a part of what
//! the surface's next commit brings, so that none lies where the text was a
//! moment ago.
//!
//! A panel with more boxes than there may be is left out whole.

use std::os::fd::OwnedFd;

use smithay::backend::renderer::pixman::{PixmanError, PixmanRenderer};
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::reexports::wayland_server::backend::protocol::Argument;
use smithay::utils::{Logical, Physical, Point, Rectangle, Size};
use window_frame::Theme;
use window_protocols::shell::{LEFT_OUT_MOST, When, surface};

use super::super::Fault;
use super::Panel;
use super::pictures::box_of;
use crate::scene::leave_out::{Has, LeaveOut, Thing, has};
use crate::scene::{Onto, Piece};
use smithay::backend::renderer::element::Id;

/// A box that is left out.
#[derive(Clone, Debug)]
struct Part {
    /// Its box, from the corner of the panel's surface.
    at: Rectangle<i32, Logical>,
    when: When,
    /// What the renderer knows its plate by.
    id: Id,
}

/// The boxes of a panel, until and since its last commit.
#[derive(Debug)]
pub struct LeftOut {
    pending: Vec<Part>,
    now: Vec<Part>,
    /// The panel's own plate, when it is left out whole.
    whole: Id,
}

impl Default for LeftOut {
    fn default() -> LeftOut {
        LeftOut { pending: Vec::new(), now: Vec::new(), whole: Id::new() }
    }
}

impl LeftOut {
    /// Does what the request `opcode` with `args` asks of the next commit's.
    ///
    /// # Errors
    ///
    /// When it names no time there is.
    pub(super) fn set(
        &mut self,
        opcode: u16,
        args: &[Argument<ObjectId, OwnedFd>],
    ) -> Result<(), Fault> {
        match (opcode, args) {
            (surface::CLEAR_LEFT_OUT, []) => self.pending.clear(),
            (
                surface::LEAVE_OUT,
                &[
                    Argument::Int(x),
                    Argument::Int(y),
                    Argument::Uint(width),
                    Argument::Uint(height),
                    Argument::Uint(when),
                ],
            ) => {
                let bad = Fault(surface::BAD_VALUE, c"there is no such time to be left out");
                let when = When::of(when).ok_or(bad)?;
                let at = box_of((x, y, width, height));
                // One more than there may be is kept, and says so.
                if let Some(at) = at.filter(|_| self.pending.len() <= LEFT_OUT_MOST) {
                    self.pending.push(Part { at, when, id: Id::new() });
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// The surface was committed.
    pub(super) fn committed(&mut self) {
        // A box that is where it was keeps what it is known by, or a stream
        // would take its plate for another with every commit.
        for part in &mut self.pending {
            let same = |now: &&Part| now.at == part.at && now.when == part.when;
            if let Some(now) = self.now.iter().find(same) {
                part.id = now.id.clone();
            }
        }
        self.now.clone_from(&self.pending);
    }

    /// The boxes of a panel of `size` that `leaves` has a plate for.
    fn plates(
        &self,
        size: Size<i32, Logical>,
        leaves: &LeaveOut,
    ) -> Vec<(Id, Rectangle<i32, Logical>)> {
        let all = Rectangle::from_size(size);
        if self.now.len() > LEFT_OUT_MOST {
            return vec![(self.whole.clone(), all)];
        }
        let out = |part: &&Part| {
            let thing = match part.when {
                When::Always => Thing::Marked,
                When::Secret => Thing::Keys { secret: leaves.secret() },
                When::Shared => Thing::Banner,
            };
            has(thing, leaves.whom()) != Has::Itself
        };
        let parts = self.now.iter().filter(out);
        parts.filter_map(|part| Some((part.id.clone(), part.at.intersection(all)?))).collect()
    }
}

impl Panel {
    /// Whether `leaves` leaves all of it out: one box at the least is as
    /// large as it.
    pub(super) fn is_left_out(&self, leaves: &LeaveOut) -> bool {
        let Some(size) = self.drawn_size() else { return false };
        let plates = self.left_out.plates(size, leaves);
        plates.iter().any(|(_, at)| *at == Rectangle::from_size(size))
    }

    /// Adds to `pieces` the plates of the parts of it that `leaves` leaves
    /// out, for a picture `onto` in which its corner is at the pixel `corner`.
    ///
    /// # Errors
    ///
    /// If the renderer cannot take in pixels of windowd's own.
    pub(super) fn plate_pieces(
        &self,
        renderer: &mut PixmanRenderer,
        (theme, leaves): (&Theme, &LeaveOut),
        (corner, onto): (Point<i32, Physical>, Onto),
        pieces: &mut Vec<Piece>,
    ) -> Result<(), PixmanError> {
        let Some(size) = self.drawn_size() else { return Ok(()) };
        for (id, at) in self.left_out.plates(size, leaves) {
            // Each edge a pixel outward where it is between two.
            let lies = at.to_f64().to_physical(onto.zoom()).to_i32_up();
            let lies = Rectangle::new(corner + lies.loc, lies.size);
            leaves.stands(renderer, (theme, onto), (id, lies), pieces)?;
        }
        Ok(())
    }
}
