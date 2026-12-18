// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The touches on a touchpad: each finger in its slot, from where it
//! landed to where it is, and what it is taken for ([`Role`]).
//!
//! A finger is the same touch from the frame it lands in to the one it
//! lifts in: in the same slot, with the same number from the device. A
//! slot that shows another number is a finger that lifted and another
//! that landed between two frames. [`crate::palm`] says each touch's
//! role, frame by frame; the engine counts touches by role.

use crate::{Frame, Place, Surface};

/// What a touch is taken for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// A finger: it counts for everything.
    Finger,
    /// A palm, as the touchpad says: it never counts.
    Palm,
    /// A hand that typed: it landed just after a key, and does nothing
    /// until it lifts.
    Typing,
    /// It landed at a side and has not come in: it does nothing yet.
    Edge,
    /// It landed at a side and came in late: it moves the pointer when
    /// nothing else does, and never taps, scrolls or swipes.
    EdgeInside,
    /// A thumb resting at a clickpad's bottom: it may press the pad,
    /// and does nothing else.
    Thumb,
    /// On the top strip of a touchpad that has the pointing stick's
    /// buttons there: it presses them, and does nothing else.
    Top,
}

/// One finger on the touchpad.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Touch {
    /// Its slot.
    pub slot: usize,
    /// The device's number for it.
    pub id: i32,
    /// When it landed.
    pub began_ns: u64,
    /// Where it landed.
    pub start: Place,
    /// Where it is.
    pub at: Place,
    /// Where it was at the frame before: where it landed, in the frame
    /// it lands in.
    pub last: Place,
    /// The farthest it has been from where it landed, in millimeters.
    pub farthest: f64,
    /// Whether the device calls it a palm in this frame.
    pub palm: bool,
    /// What it is taken for.
    pub role: Role,
    /// Whether it landed in this frame.
    pub fresh: bool,
}

/// The touches on a touchpad, in the order of their slots.
#[derive(Debug, Default)]
pub struct Touches {
    all: Vec<Touch>,
}

impl Touches {
    /// Takes the touchpad's next `frame`: touches that lifted go,
    /// those that landed come, and the others move.
    pub fn take(&mut self, frame: &Frame, surface: &Surface) {
        let mut all = Vec::with_capacity(frame.contacts.len());
        for contact in &frame.contacts {
            let at = surface.place(contact.x, contact.y);
            let same = |touch: &&Touch| touch.slot == contact.slot && touch.id == contact.id;
            let touch = match self.all.iter().find(same) {
                Some(touch) => Touch {
                    last: touch.at,
                    at,
                    farthest: touch.farthest.max(at.minus(touch.start).length()),
                    palm: contact.palm,
                    fresh: false,
                    ..*touch
                },
                None => Touch {
                    slot: contact.slot,
                    id: contact.id,
                    began_ns: frame.time_ns,
                    start: at,
                    at,
                    last: at,
                    farthest: 0.0,
                    palm: contact.palm,
                    role: Role::Finger,
                    fresh: true,
                },
            };
            all.push(touch);
        }
        self.all = all;
    }

    /// Every touch, for [`crate::palm`] to say what each is.
    pub fn all_mut(&mut self) -> &mut [Touch] {
        &mut self.all
    }

    /// Every touch.
    pub fn all(&self) -> &[Touch] {
        &self.all
    }

    /// How many touches are taken for `role`.
    pub fn count(&self, role: Role) -> usize {
        self.all.iter().filter(|touch| touch.role == role).count()
    }

    /// How many fingers were fingers at the frame before, too.
    pub fn count_old(&self) -> usize {
        self.all.iter().filter(|touch| touch.role == Role::Finger && !touch.fresh).count()
    }

    /// The slot of the one touch taken for `role`, if exactly one is.
    pub fn single(&self, role: Role) -> Option<usize> {
        let mut of_role = self.all.iter().filter(|touch| touch.role == role);
        match (of_role.next(), of_role.next()) {
            (Some(touch), None) => Some(touch.slot),
            _ => None,
        }
    }

    /// Where the touches taken for `role` are.
    pub fn places(&self, role: Role) -> Vec<Place> {
        self.all.iter().filter(|touch| touch.role == role).map(|touch| touch.at).collect()
    }

    /// Where the touch in `slot` is, if one is there.
    pub fn place_of(&self, slot: usize) -> Option<Place> {
        self.all.iter().find(|touch| touch.slot == slot).map(|touch| touch.at)
    }

    /// Whether a finger has been more than `mm` from where it landed.
    pub fn moved_far(&self, mm: f64) -> bool {
        self.all.iter().any(|touch| touch.role == Role::Finger && touch.farthest > mm)
    }

    /// The slot of the touch that moved most since the frame before, of
    /// those that may move the pointer while a button is held: if none
    /// moved, `current`'s, while it is there.
    pub fn most_moved(&self, current: Option<usize>) -> Option<usize> {
        let may = |touch: &&Touch| !matches!(touch.role, Role::Palm | Role::Typing | Role::Top);
        let moved = |touch: &Touch| touch.at.minus(touch.last).length();
        let most = self
            .all
            .iter()
            .filter(may)
            .filter(|touch| moved(touch) > 0.0)
            .max_by(|one, other| moved(one).total_cmp(&moved(other)));
        match most {
            Some(touch) => Some(touch.slot),
            None => current.filter(|slot| self.all.iter().filter(may).any(|t| t.slot == *slot)),
        }
    }
}
