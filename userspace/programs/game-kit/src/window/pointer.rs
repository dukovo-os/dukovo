// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Holding the pointer to the window, and the mouse's own motion (ADR
//! 0728).
//!
//! A game that moves something with the mouse has no use for a pointer
//! that stops at the screen's edge. It asks for the pointer to be held
//! ([`Pointer::hold`]); the window server locks it where it is, hides
//! it, and tells the mouse's own unaccelerated motion
//! (`zwp_relative_pointer_v1`), which a swipe of any length makes whole.
//! The lock is the game's wish, and the window server says when it
//! holds, while the window has the pointer and is the one the person
//! works in: another window by the keys, or the list of windows, is
//! always a way out. The lock is asked for once, so it is gone when it
//! stops holding, and the game asks again when it wants the pointer
//! held again.

use wayland_client::protocol::wl_surface;
use wayland_protocols::wp::pointer_constraints::zv1::client::{
    zwp_locked_pointer_v1, zwp_pointer_constraints_v1,
};
use wayland_protocols::wp::relative_pointer::zv1::client::zwp_relative_pointer_v1;

use super::desktop::Desktop;

/// Whether the pointer is to be held, and what holds it.
#[derive(Debug, Default)]
pub struct Pointer {
    /// What the game wants.
    wanted: bool,
    /// Whether the window server holds the pointer now.
    holds: bool,
    locked: Option<zwp_locked_pointer_v1::ZwpLockedPointerV1>,
    mouse: Option<zwp_relative_pointer_v1::ZwpRelativePointerV1>,
}

impl Pointer {
    /// The game wants the pointer held.
    pub fn hold(&mut self) {
        self.wanted = true;
    }

    /// The game wants the pointer free.
    pub fn release(&mut self) {
        self.wanted = false;
    }

    /// Whether the window server holds the pointer now.
    pub fn holds(&self) -> bool {
        self.holds
    }

    /// Makes the lock and the mouse's object when the pointer is to be
    /// held and has none, and ends them when it is to be free. Returns
    /// whether a pointer that was held is free now.
    ///
    /// Without a seat's pointer or either protocol the wish stays, and
    /// the pointer is not held: the game goes on with the pointer's
    /// place.
    pub fn follow(&mut self, desktop: &mut Desktop, surface: &wl_surface::WlSurface) -> bool {
        if self.wanted && self.locked.is_none() {
            self.lock(desktop, surface);
            false
        } else if !self.wanted && self.locked.is_some() {
            self.end(desktop)
        } else {
            false
        }
    }

    /// Asks for the pointer to be locked and the mouse's motion to be
    /// told.
    fn lock(&mut self, desktop: &Desktop, surface: &wl_surface::WlSurface) {
        let told = &desktop.told;
        let (Some(constraints), Some(mice), Some(pointer)) =
            (&told.constraints, &told.mice, &told.pointer)
        else {
            return;
        };
        let handle = desktop.handle();
        let lifetime = zwp_pointer_constraints_v1::Lifetime::Oneshot;
        self.locked = Some(constraints.lock_pointer(surface, pointer, None, lifetime, &handle, ()));
        self.mouse = Some(mice.get_relative_pointer(pointer, &handle, ()));
        // A constraint holds from the surface's next commit.
        surface.commit();
    }

    /// The window server holds the pointer, or does not any more. A
    /// lock that ended is let go, and the pointer shows again. Returns
    /// whether that changes whether the pointer is held, which the game
    /// is told.
    pub fn held(&mut self, desktop: &mut Desktop, holds: bool) -> bool {
        if holds {
            desktop.hide_pointer();
            return !std::mem::replace(&mut self.holds, true);
        }
        self.wanted = false;
        self.end(desktop)
    }

    /// Lets the lock and the mouse's object go. Returns whether the
    /// pointer was held.
    fn end(&mut self, desktop: &mut Desktop) -> bool {
        if let Some(locked) = self.locked.take() {
            locked.destroy();
        }
        if let Some(mouse) = self.mouse.take() {
            mouse.destroy();
        }
        let was = std::mem::take(&mut self.holds);
        if was {
            desktop.show_pointer();
        }
        was
    }

    /// The window server is gone: what held the pointer went with it,
    /// and nothing is asked of it. Returns whether the pointer was
    /// held.
    pub fn gone(&mut self) -> bool {
        self.wanted = false;
        self.locked = None;
        self.mouse = None;
        std::mem::take(&mut self.holds)
    }
}
