// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pointer held in a window, for a game that turns its view with the
//! mouse.
//!
//! An app asks with [`Platform::hold_pointer`](crate::Platform::hold_pointer)
//! and hears what came of it as [`Event::PointerHold`](crate::Event). While
//! the pointer is held it stays where it was, hidden or not as the app has
//! it, and what the mouse does comes as [`PointerMotion`]: how far, and not
//! where.
//!
//! The window server decides when a hold holds and when it ends, and no app
//! can keep it. A person who goes to another window, opens the menu or locks
//! the screen has the pointer back at once, and the app hears
//! [`PointerHold::LetGo`].

use std::time::Duration;

use crate::{Modifiers, WindowId};

/// What became of the pointer's hold in a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerHold {
    /// The window holds the pointer from here on.
    Held,
    /// The pointer is the person's again. The window holds it no more until
    /// it asks again.
    LetGo,
    /// The window server doesn't hold the pointer now. It may still come to,
    /// as when the person's hand goes from a tablet to a mouse, and then says
    /// [`PointerHold::Held`].
    Refused,
}

/// How far a mouse moved while a window held the pointer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointerMotion {
    /// The window that holds the pointer.
    pub window: WindowId,
    /// How far the pointer would have gone, in points, right and down: with
    /// the speed the person set for their pointer.
    pub by: (f64, f64),
    /// How far the mouse itself went, in its own counts, before that speed.
    pub raw: (f64, f64),
    /// The modifiers held.
    pub modifiers: Modifiers,
    /// When, on the monotonic clock.
    pub time: Duration,
}
