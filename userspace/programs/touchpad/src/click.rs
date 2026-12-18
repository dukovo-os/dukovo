// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which button pressing a clickpad is.
//!
//! A clickpad's whole surface is one button, which the device reports
//! as the left. What it stands for depends on the fingers when it goes
//! down ([`crate::ClickMethod`]): by how many touch, one the left, two
//! the right and three the middle, not counting a thumb resting at the
//! bottom; by where, the bottom strip's right part the right and the
//! rest the left; or, as Windows does, two fingers or more by how many
//! and one by where. On a touchpad whose top strip is a pointing
//! stick's buttons, a finger there presses those, whatever the method.

use radix_abi::input::{BTN_LEFT, BTN_MIDDLE, BTN_RIGHT};

use crate::contacts::{Role, Touch, Touches};
use crate::{Act, ClickMethod, Surface};

/// How much of a clickpad's height is its bottom strip, where a press
/// is the left or the right button by where it is.
const BOTTOM: f64 = 0.15;

/// How much of the bottom strip's width, from its right edge, is the
/// right button.
const RIGHT: f64 = 0.40;

/// How tall the top strip of a touchpad with a pointing stick's buttons
/// is, in millimeters, as Linux's libinput has it.
pub const TOP_STRIP_MM: f64 = 10.0;

/// Where the top strip's left button ends and its right begins, as
/// parts of its width: the middle button is between.
const TOP_THIRDS: (f64, f64) = (0.40, 0.60);

/// A press of a touchpad's button.
#[derive(Clone, Copy, Debug)]
pub struct Pressing {
    /// How many fingers it counts beyond those in its slots.
    pub extra: usize,
    /// The button the device says went down.
    pub code: u16,
}

/// The button a press of `surface`'s button, `pressing`, stands for,
/// as it goes down, with the fingers `touches` and the person's
/// `method`.
pub fn button(
    surface: &Surface,
    method: ClickMethod,
    touches: &Touches,
    pressing: Pressing,
) -> Act {
    let size = surface.size();
    if let Some(top) = touches.all().iter().find(|touch| touch.role == Role::Top) {
        let along = top.at.x / size.x;
        let code = if along < TOP_THIRDS.0 {
            BTN_LEFT
        } else if along < TOP_THIRDS.1 {
            BTN_MIDDLE
        } else {
            BTN_RIGHT
        };
        return Act::StickButton { code, pressed: true };
    }
    if !surface.clickpad {
        return Act::Button { code: pressing.code, pressed: true };
    }
    let fingers = touches.all().iter().filter(|touch| presses(touch)).count() + pressing.extra;
    let by_fingers = match fingers {
        0 | 1 => BTN_LEFT,
        2 => BTN_RIGHT,
        _ => BTN_MIDDLE,
    };
    let code = match method {
        ClickMethod::Fingers => by_fingers,
        ClickMethod::Both if fingers >= 2 => by_fingers,
        ClickMethod::Areas | ClickMethod::Both => by_area(touches.all(), size),
    };
    Act::Button { code, pressed: true }
}

/// Whether `touch` counts as a finger pressing: not a thumb, a palm,
/// or a hand that typed.
fn presses(touch: &Touch) -> bool {
    matches!(touch.role, Role::Finger | Role::Edge | Role::EdgeInside)
}

/// The button a press is by where the lowest touch in the bottom strip
/// is, a thumb's too, on a clickpad of `size`: the left where none is.
fn by_area(touches: &[Touch], size: crate::Place) -> u16 {
    let in_strip = |touch: &&Touch| {
        !matches!(touch.role, Role::Palm | Role::Typing) && touch.at.y >= size.y * (1.0 - BOTTOM)
    };
    let lowest =
        touches.iter().filter(in_strip).max_by(|one, other| one.at.y.total_cmp(&other.at.y));
    match lowest {
        Some(touch) if touch.at.x >= size.x * (1.0 - RIGHT) => BTN_RIGHT,
        _ => BTN_LEFT,
    }
}
