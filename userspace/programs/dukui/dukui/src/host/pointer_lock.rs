// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pointer held still for a game's view, whose loop hears how far the
//! mouse goes in place of where the pointer is (section 16.9 of the design).
//!
//! The view says that it wants the pointer, and the window server says
//! whether it has it. In between stands the person, who can always take the
//! pointer back and from whom nothing else takes it:
//!
//! - The window asks only once the person pressed a key or a button in it.
//!   No timer, no script and no app that has just started takes the pointer.
//! - It asks only while the view has the focus and the window the keyboard,
//!   and lets go when either goes: a dialog opens, or the person works in
//!   another window.
//! - When the window server ends the hold, as for the Super key, the window
//!   doesn't ask again before another press, whatever the view says, and the
//!   view's component is told.
//!
//! While the pointer is held it is hidden, and its buttons and wheel go to
//! the view, wherever in the window it was. A view in a dialog of the window
//! hears where the pointer is, as if it had asked for nothing.

use dukui_platform::{CursorShape, Platform, PointerHold, PointerMotion};

use super::{Common, WindowHost};
use crate::game::PointerLock;
use crate::layout::{Point, Vector};
use crate::log;
use crate::system::{self, Feature};
use crate::widget::Event;

/// How far a window is with holding the pointer.
#[derive(Debug, Default)]
pub(super) struct Hold {
    /// The person pressed something in the window since they last had the
    /// pointer back.
    pressed: bool,
    /// The view the pointer was asked for, by its serial, and what came of
    /// it; free until the window server says.
    asked: Option<(u64, PointerLock)>,
    /// The shape the pointer shows when it isn't held.
    pub(super) shape: CursorShape,
}

impl Hold {
    /// The view that holds the pointer.
    pub(super) fn holder(&self) -> Option<u64> {
        self.asked.filter(|(_, lock)| *lock == PointerLock::Held).map(|(view, _)| view)
    }

    /// The person pressed a key or a button in the window.
    pub(super) fn person_pressed(&mut self) {
        self.pressed = true;
    }

    /// The person went from the window: it is to ask for nothing until they
    /// press something in it again.
    pub(super) fn person_left(&mut self) {
        self.pressed = false;
    }
}

impl WindowHost {
    /// Asks the platform to hold the pointer for the view that wants it, or
    /// to let it go, when that changed.
    pub(super) fn tell_held_pointer<P: Platform>(&mut self, app: &mut Common<P>) {
        if !self.open {
            return;
        }
        let may = self.pointer_lock.pressed
            && self.focus_surface().0 == self.id
            && app.past_in(self.root).is_none();
        let wants = self.tree.locks_pointer().filter(|_| may);
        if wants == self.pointer_lock.asked.map(|(view, _)| view) {
            return;
        }
        if self.pointer_lock.asked.is_some() {
            if let Err(error) = app.platform.hold_pointer(self.id, false) {
                log::info(format_args!("the pointer was not let go: {error}"));
            }
            self.pointer_free(app);
        }
        let Some(view) = wants else { return };
        self.pointer_lock.asked = Some((view, PointerLock::Free));
        let can = system::supports(Feature::PointerLock);
        let asked = if can { app.platform.hold_pointer(self.id, true) } else { Ok(()) };
        if let Err(error) = &asked {
            log::info(format_args!("the pointer was not asked for: {error}"));
        }
        if !can || asked.is_err() {
            self.pointer_is(app, PointerLock::Refused);
        }
    }

    /// The window server says what became of the hold.
    pub(super) fn pointer_hold<P: Platform>(&mut self, app: &mut Common<P>, hold: PointerHold) {
        match hold {
            PointerHold::Held => self.pointer_is(app, PointerLock::Held),
            PointerHold::Refused => self.pointer_is(app, PointerLock::Refused),
            PointerHold::LetGo => {
                self.pointer_lock.person_left();
                self.pointer_free(app);
            }
        }
    }

    /// The view the pointer was asked for has it no more.
    pub(super) fn pointer_free<P: Platform>(&mut self, app: &mut Common<P>) {
        self.pointer_is(app, PointerLock::Free);
        self.pointer_lock.asked = None;
    }

    /// Tells the view that the pointer was asked for that it is `lock` now,
    /// and hides the pointer or shows it.
    fn pointer_is<P: Platform>(&mut self, app: &mut Common<P>, lock: PointerLock) {
        // Of a hold that was taken back in the meantime nothing is said.
        let Some((view, before)) = &mut self.pointer_lock.asked else { return };
        let view = *view;
        if std::mem::replace(before, lock) != lock {
            self.set_cursor(app, self.pointer_lock.shape);
        }
        let dispatched = self.tree.deliver_to_serial(view, &Event::PointerLock(lock));
        self.send(app, &dispatched.sent);
    }

    /// Where the pointer is in the window, in its points: in its middle
    /// before it came.
    #[cfg(feature = "testing")]
    pub(crate) fn pointer_place(&self) -> (f64, f64) {
        let middle =
            Point::new(f64::from(self.size.width) / 2.0, f64::from(self.size.height) / 2.0);
        let at = self.pointer.last_place().unwrap_or(middle);
        (at.x, at.y)
    }

    /// The mouse went on while a view holds the pointer.
    pub(super) fn pointer_motion<P: Platform>(
        &mut self,
        app: &mut Common<P>,
        motion: &PointerMotion,
    ) {
        let Some(view) = self.pointer_lock.holder() else { return };
        let text_size = self.tree.env().text_size;
        let by = Vector::new(motion.by.0 / text_size, motion.by.1 / text_size);
        let raw = Vector::new(motion.raw.0, motion.raw.1);
        let at = self.pointer.last_place().unwrap_or(Point::new(0.0, 0.0));
        let at = Point::new(at.x / text_size, at.y / text_size);
        let moved = self.pointer.held_moved((at, motion.time), motion.modifiers, (by, raw));
        let dispatched = self.tree.deliver_to_serial(view, &moved);
        self.send(app, &dispatched.sent);
    }
}
