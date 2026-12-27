// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pointer held in a window, and the mouse's own motion while it is
//! (`zwp_pointer_constraints_v1` and `zwp_relative_pointer_v1`, ADR 0728).
//!
//! The lock is asked for once: when the window server ends it, it is gone,
//! and the app asks anew if the person comes back to the game. A window
//! server says that a lock holds and that it ended, and never that it will
//! not come: so after asking, the window waits for two answers of the window
//! server's, by which one that gives the lock has said so, and tells the app
//! that it is refused if none came. The second is there because a window
//! server may settle what was asked only after it answered the first. The
//! request stays, so that the lock may hold later still.

use std::time::Duration;

use wayland_client::protocol::{wl_callback, wl_display};
use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop};
use wayland_protocols::wp::pointer_constraints::zv1::client::{
    zwp_locked_pointer_v1, zwp_pointer_constraints_v1,
};
use wayland_protocols::wp::relative_pointer::zv1::client::{
    zwp_relative_pointer_manager_v1, zwp_relative_pointer_v1,
};

use super::Told;
use crate::{Event, PlatformError, PointerHold, PointerMotion, WindowId};

/// What holds the pointer, where the window server offers it, and the hold
/// that a window asked for.
#[derive(Debug, Default)]
pub(super) struct PointerLock {
    pub(super) constraints: Option<zwp_pointer_constraints_v1::ZwpPointerConstraintsV1>,
    pub(super) motions: Option<zwp_relative_pointer_manager_v1::ZwpRelativePointerManagerV1>,
    asked: Option<Asked>,
}

/// A hold that a window asked for.
#[derive(Debug)]
struct Asked {
    window: WindowId,
    lock: zwp_locked_pointer_v1::ZwpLockedPointerV1,
    motion: zwp_relative_pointer_v1::ZwpRelativePointerV1,
    held: bool,
    /// The answer awaited, until it is known whether the lock came.
    awaited: Option<wl_callback::WlCallback>,
}

impl Asked {
    /// Takes the request back, and the lock with it.
    fn end(self) {
        self.lock.destroy();
        self.motion.destroy();
    }
}

impl PointerLock {
    /// Whether the window server has all it takes.
    pub(super) fn is_offered(&self) -> bool {
        self.constraints.is_some() && self.motions.is_some()
    }

    /// The window `window` holds the pointer no more, or is gone.
    pub(super) fn forget(&mut self, window: WindowId) {
        if let Some(asked) = self.asked.take_if(|asked| asked.window == window) {
            asked.end();
        }
    }
}

impl Told {
    /// Has `window` hold the pointer, if it `holds` it, or let it go.
    pub(super) fn hold_pointer(
        &mut self,
        window: WindowId,
        holds: bool,
        display: &wl_display::WlDisplay,
        handle: &QueueHandle<Told>,
    ) -> Result<(), PlatformError> {
        let surface = &self.windows.get(&window).ok_or(PlatformError::NoWindow(window))?.surface;
        if !holds {
            self.pointer_lock.forget(window);
            return Ok(());
        }
        let offered = &self.pointer_lock;
        if offered.asked.as_ref().is_some_and(|asked| asked.window == window) {
            return Ok(());
        }
        let (Some(constraints), Some(motions)) = (&offered.constraints, &offered.motions) else {
            return Ok(());
        };
        let Some(pointer) = &self.pointer.object else {
            self.events.push_back(Event::PointerHold { window, hold: PointerHold::Refused });
            return Ok(());
        };
        // A surface has one lock at most, and only the window the person is
        // in can hold the pointer: that of another is taken back.
        let once = zwp_pointer_constraints_v1::Lifetime::Oneshot;
        let asked = Asked {
            window,
            lock: constraints.lock_pointer(surface, pointer, None, once, handle, ()),
            motion: motions.get_relative_pointer(pointer, handle, ()),
            held: false,
            awaited: Some(display.sync(handle, Answered::First)),
        };
        if let Some(before) = self.pointer_lock.asked.replace(asked) {
            before.end();
        }
        Ok(())
    }

    /// The seat has no pointer any more: none is held.
    pub(super) fn lose_hold(&mut self) {
        if let Some(asked) = self.pointer_lock.asked.take() {
            let hold = if asked.held { PointerHold::LetGo } else { PointerHold::Refused };
            self.events.push_back(Event::PointerHold { window: asked.window, hold });
            asked.end();
        }
    }

    /// The window server answered `callback`. After the second answer, a
    /// lock that didn't come is refused.
    fn hold_answered(
        &mut self,
        callback: &wl_callback::WlCallback,
        which: Answered,
        connection: &Connection,
        handle: &QueueHandle<Told>,
    ) {
        let Some(asked) = &mut self.pointer_lock.asked else { return };
        if asked.awaited.take_if(|awaited| awaited == callback).is_none() || asked.held {
            return;
        }
        match which {
            Answered::First => {
                asked.awaited = Some(connection.display().sync(handle, Answered::Second));
            }
            Answered::Second => {
                let window = asked.window;
                self.events.push_back(Event::PointerHold { window, hold: PointerHold::Refused });
            }
        }
    }
}

/// Which answer of the window server's a round trip is, after a lock was
/// asked for.
#[derive(Clone, Copy, Debug)]
pub(super) enum Answered {
    First,
    Second,
}

impl Dispatch<wl_callback::WlCallback, Answered> for Told {
    fn event(
        told: &mut Told,
        callback: &wl_callback::WlCallback,
        event: wl_callback::Event,
        which: &Answered,
        connection: &Connection,
        handle: &QueueHandle<Told>,
    ) {
        if let wl_callback::Event::Done { .. } = event {
            told.hold_answered(callback, *which, connection, handle);
        }
    }
}

impl Dispatch<zwp_locked_pointer_v1::ZwpLockedPointerV1, ()> for Told {
    fn event(
        told: &mut Told,
        lock: &zwp_locked_pointer_v1::ZwpLockedPointerV1,
        event: zwp_locked_pointer_v1::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        // A lock that was taken back may still have been told of.
        let asked = &mut told.pointer_lock.asked;
        let Some(ours) = asked.as_mut().filter(|asked| asked.lock == *lock) else { return };
        let window = ours.window;
        let hold = match event {
            zwp_locked_pointer_v1::Event::Locked => {
                ours.held = true;
                PointerHold::Held
            }
            zwp_locked_pointer_v1::Event::Unlocked => {
                if let Some(ended) = asked.take() {
                    ended.end();
                }
                PointerHold::LetGo
            }
            _ => return,
        };
        told.events.push_back(Event::PointerHold { window, hold });
    }
}

impl Dispatch<zwp_relative_pointer_v1::ZwpRelativePointerV1, ()> for Told {
    fn event(
        told: &mut Told,
        motion: &zwp_relative_pointer_v1::ZwpRelativePointerV1,
        event: zwp_relative_pointer_v1::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        let zwp_relative_pointer_v1::Event::RelativeMotion {
            utime_hi,
            utime_lo,
            dx,
            dy,
            dx_unaccel,
            dy_unaccel,
        } = event
        else {
            return;
        };
        // While the pointer goes about, where it is says all.
        let asked = told.pointer_lock.asked.as_ref();
        let Some(asked) = asked.filter(|asked| asked.held && asked.motion == *motion) else {
            return;
        };
        told.events.push_back(Event::Motion(PointerMotion {
            window: asked.window,
            by: (dx, dy),
            raw: (dx_unaccel, dy_unaccel),
            modifiers: told.keyboard.held_modifiers(),
            time: Duration::from_micros(u64::from(utime_hi) << 32 | u64::from(utime_lo)),
        }));
    }
}

delegate_noop!(Told: zwp_pointer_constraints_v1::ZwpPointerConstraintsV1);
delegate_noop!(Told: zwp_relative_pointer_manager_v1::ZwpRelativePointerManagerV1);
