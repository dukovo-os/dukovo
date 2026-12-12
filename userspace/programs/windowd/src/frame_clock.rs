// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! When a window's frames must arrive (`dukovo_frame_clock_v1`, ADR
//! 1078).
//!
//! A program that draws a frame for each refresh, as it does while
//! something moves, asks for its window's frame clock. windowd tells
//! it the screen most of the window is on, whose refreshes the window
//! follows, that screen's refresh, and the lead: how long before a
//! refresh a commit must come to show at it. The lead is the screen's
//! ([`crate::screens`]): the card's latch and the time windowd plans
//! to draw a frame in, which changes with what windowd draws. So that
//! a program is not woken at each frame for that, the lead is told
//! again only once it moved by [`LEAD_STEP_NS`] or more since it was
//! last told.
//!
//! Each clock is settled after the windows are ([`settle`]): a window
//! that moved to another screen is told that screen, and its timing if
//! it differs, in one batch that `done` ends.
//!
//! The protocol is spoken from the tables of `window-protocols`, with
//! no code written by a tool.
//!
//! [`LEAD_STEP_NS`]: window_protocols::frame_clock::LEAD_STEP_NS

use std::cell::RefCell;
use std::os::fd::{OwnedFd, RawFd};
use std::sync::Arc;

use smithay::desktop::Window;
use smithay::output::Output;
use smithay::reexports::wayland_server::backend::protocol::{Argument, Message};
use smithay::reexports::wayland_server::backend::{
    ClientId, GlobalHandler, GlobalId, Handle, ObjectData, ObjectId,
};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{DisplayHandle, Resource};
use smithay::wayland::compositor::get_role;
use smithay::wayland::shell::xdg::XDG_TOPLEVEL_ROLE;
use window_protocols::frame_clock::{MANAGER, Timing, clock, manager};

use crate::shell::Shell;
use crate::windows::Windows;

/// What windowd keeps of one window's frame clock.
#[derive(Debug, Default)]
struct Clock {
    /// The program's object, while it has one.
    object: Option<ObjectId>,
    /// The screen the program was last told the window follows.
    screen: Option<Output>,
    /// The timing it was last told.
    told: Option<Timing>,
}

impl Clock {
    /// The clock of `window`, if a program ever asked for it.
    fn of(window: &Window) -> Option<&RefCell<Clock>> {
        window.user_data().get::<RefCell<Clock>>()
    }

    /// Tells the program what changed of the window's clock, now that
    /// the window follows `screen`, whose timing is `timing`.
    fn settle(&mut self, display: &DisplayHandle, screen: &Output, timing: Timing) {
        let Some(object) = self.object.clone() else { return };
        let moved = self.screen.as_ref() != Some(screen);
        let timed = self.told.is_none_or(|told| told.differs(timing));
        if !moved && !timed {
            return;
        }
        let send = |opcode: u16, args: Vec<Argument<ObjectId, RawFd>>| {
            let event = Message { sender_id: object.clone(), opcode, args: args.into() };
            // A program that is gone hears nothing, and is let go of
            // when the desktop finds it gone.
            let _ = display.backend_handle().send_event(event);
        };
        if moved {
            // As each wl_output the program bound for the screen names
            // it; a program that bound none is told the timing alone.
            if let Ok(client) = display.get_client(object.clone()) {
                for output in screen.client_outputs(&client) {
                    send(clock::OUTPUT, vec![Argument::Object(output.id())]);
                }
            }
            self.screen = Some(screen.clone());
        }
        if timed {
            let Timing { refresh_ns, lead_ns, flags } = timing;
            let args = [refresh_ns, lead_ns, flags].map(Argument::Uint);
            send(clock::TIMING, args.into());
            self.told = Some(timing);
        }
        send(clock::DONE, Vec::new());
    }
}

/// Tells each window's program what changed of its frame clock: the
/// screen most of the window is on, and that screen's timing from
/// `timings`. A window on no screen is told nothing until it is on one.
pub fn settle(windows: &Windows, display: &DisplayHandle, timings: &[(Output, Timing)]) {
    for framed in windows.stacked() {
        let Some(clock) = Clock::of(&framed.window) else { continue };
        let Some(screen) = windows.main_screen(&framed.window) else { continue };
        let Some((_, timing)) = timings.iter().find(|(output, _)| output == screen) else {
            continue;
        };
        clock.borrow_mut().settle(display, screen, *timing);
    }
}

/// The global, and each program's bound manager: a manager keeps
/// nothing.
#[derive(Debug)]
struct Manager;

/// A program's frame clock for the window whose own surface is
/// `surface`, or for none: the window was gone when it was made.
#[derive(Debug)]
struct Object {
    surface: Option<WlSurface>,
}

/// Offers the frame clock manager on `display`. The global stays for
/// as long as the display does.
pub fn offer(display: &DisplayHandle) -> GlobalId {
    display.backend_handle().create_global::<Shell>(&MANAGER, MANAGER.version, Arc::new(Manager))
}

impl GlobalHandler<Shell> for Manager {
    fn bind(
        self: Arc<Self>,
        _handle: &Handle,
        _shell: &mut Shell,
        _client: ClientId,
        _global: GlobalId,
        _manager: ObjectId,
    ) -> Arc<dyn ObjectData<Shell>> {
        self
    }
}

impl ObjectData<Shell> for Manager {
    fn request(
        self: Arc<Self>,
        handle: &Handle,
        shell: &mut Shell,
        _client: ClientId,
        request: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData<Shell>>> {
        // The backend has held the arguments to the table: the other
        // request, `destroy`, has none and makes nothing.
        let [Argument::NewId(object), Argument::Object(surface)] = &request.args[..] else {
            return None;
        };
        debug_assert_eq!(request.opcode, manager::GET_FRAME_CLOCK);
        let display = DisplayHandle::from(handle.clone());
        let surface = WlSurface::from_id(&display, surface.clone()).ok()?;
        if get_role(&surface) != Some(XDG_TOPLEVEL_ROLE) {
            let said = c"the surface is not an xdg_toplevel's".to_owned();
            handle.post_error(request.sender_id, manager::ROLE, said);
            return None;
        }
        // A surface keeps its role after its toplevel is destroyed: a
        // clock asked for then has no window, and does nothing.
        let Some(window) = shell.window_with(&surface) else {
            return Some(Arc::new(Object { surface: None }));
        };
        let clock = window.user_data().get_or_insert(|| RefCell::new(Clock::default()));
        let mut clock = clock.borrow_mut();
        if clock.object.is_some() {
            let said = c"the surface has a frame clock already".to_owned();
            handle.post_error(request.sender_id, manager::ALREADY, said);
            return None;
        }
        // Told at the next settle, once the window is on a screen.
        *clock = Clock { object: Some(object.clone()), ..Clock::default() };
        Some(Arc::new(Object { surface: Some(surface) }))
    }

    fn destroyed(
        self: Arc<Self>,
        _handle: &Handle,
        _shell: &mut Shell,
        _client: ClientId,
        _manager: ObjectId,
    ) {
    }
}

impl ObjectData<Shell> for Object {
    fn request(
        self: Arc<Self>,
        _handle: &Handle,
        _shell: &mut Shell,
        _client: ClientId,
        _request: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData<Shell>>> {
        // The one request, `destroy`, is told of in `destroyed`.
        None
    }

    fn destroyed(
        self: Arc<Self>,
        _handle: &Handle,
        shell: &mut Shell,
        _client: ClientId,
        object: ObjectId,
    ) {
        let window = self.surface.as_ref().and_then(|surface| shell.window_with(surface));
        let Some(clock) = window.as_ref().and_then(Clock::of) else { return };
        let mut clock = clock.borrow_mut();
        // A surface may have become another window's since; that
        // window's clock is not this one.
        if clock.object.as_ref() == Some(&object) {
            *clock = Clock::default();
        }
    }
}
