// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pointer held in a window, on the platform with no screen.
//!
//! A window that asks has the pointer at the next turn. It loses it when it
//! loses the keyboard, which is how windowd gives a person their pointer
//! back. A test says that there is nothing to hold the pointer with, as
//! where the pointer is a tablet's or comes from afar.

use super::Headless;
use crate::{Event, PointerHold, WindowId};

/// Who holds the pointer.
#[derive(Debug, Default)]
pub(super) struct PointerLock {
    holder: Option<WindowId>,
    refuses: bool,
}

impl PointerLock {
    /// The window `window` is gone, and its hold with it.
    pub(super) fn forget(&mut self, window: WindowId) {
        self.holder.take_if(|holder| *holder == window);
    }
}

impl Headless {
    /// Has every hold of the pointer be refused from here on, if `refuses`.
    /// A hold there is stays.
    pub fn refuse_pointer_holds(&mut self, refuses: bool) {
        self.pointer_lock.refuses = refuses;
    }

    /// The window that holds the pointer, if one does.
    pub fn pointer_holder(&self) -> Option<WindowId> {
        self.pointer_lock.holder
    }

    /// Has `window` hold the pointer or let it go, as its app asks.
    pub(super) fn set_pointer_hold(&mut self, window: WindowId, holds: bool) {
        if !holds {
            self.pointer_lock.forget(window);
            return;
        }
        let hold = if self.pointer_lock.refuses {
            PointerHold::Refused
        } else {
            self.pointer_lock.holder = Some(window);
            PointerHold::Held
        };
        self.events.push_back(Event::PointerHold { window, hold });
    }

    /// The person went from `window`, which holds the pointer no more.
    pub(super) fn end_pointer_hold(&mut self, window: WindowId) {
        if self.pointer_lock.holder == Some(window) {
            self.pointer_lock.holder = None;
            self.events.push_back(Event::PointerHold { window, hold: PointerHold::LetGo });
        }
    }
}
