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
//! that moved to another screen is told that screen, and its timing and
//! the screen's size in pixels if they differ, in one batch that `done`
//! ends.
//!
//! A program that bound version 2 is also told that its window will
//! likely be shown ([`about_to_show`]) and that the show will not come
//! ([`show_canceled`]), which the window manager sends from its own
//! timers ([`crate::hints`]).
//!
//! A panel of the desktop's own has a clock as a window has, of the
//! screen it is on ([`crate::shell_protocol::surfaces`]).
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
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::State;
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
use crate::shell_protocol::surfaces::{ROLE, Surfaces};
use crate::windows::Windows;

/// What windowd keeps of the frame clock of one window, or of one panel.
#[derive(Debug, Default)]
pub struct Clock {
    /// The program's object, while it has one.
    object: Option<ObjectId>,
    /// The screen the program was last told the window follows.
    screen: Option<Output>,
    /// The timing it was last told.
    told: Option<Timing>,
    /// The size in pixels of the screen it was last told, which only a
    /// program of version 2 is.
    sized: Option<(u32, u32)>,
    /// The version of the manager the program bound.
    version: u32,
}

impl Clock {
    /// The clock of `window`, if a program ever asked for it.
    fn of(window: &Window) -> Option<&RefCell<Clock>> {
        window.user_data().get::<RefCell<Clock>>()
    }

    /// Whether a program has an object for it.
    pub fn is_kept(&self) -> bool {
        self.object.is_some()
    }

    /// Sends the event `opcode` with `args` to the program, which, if
    /// it is gone, hears nothing and is let go of when the desktop
    /// finds it gone.
    fn send(&self, display: &DisplayHandle, opcode: u16, args: Vec<Argument<ObjectId, RawFd>>) {
        let Some(object) = self.object.clone() else { return };
        let event = Message { sender_id: object, opcode, args: args.into() };
        let _ = display.backend_handle().send_event(event);
    }

    /// Whether the program bound a version of the manager that has the
    /// events of version 2.
    fn has_hints(&self) -> bool {
        self.version >= clock::SINCE_HINTS
    }

    /// Tells the program what changed of the window's clock, now that
    /// the window follows `screen`, whose timing is `timing` and whose
    /// size in pixels is `size`.
    fn settle(
        &mut self,
        display: &DisplayHandle,
        screen: &Output,
        timing: Timing,
        size: (u32, u32),
    ) {
        let Some(object) = self.object.clone() else { return };
        let moved = self.screen.as_ref() != Some(screen);
        let timed = self.told.is_none_or(|told| told.differs(timing));
        let sized = self.has_hints() && self.sized != Some(size);
        if !moved && !timed && !sized {
            return;
        }
        if moved {
            // As each wl_output the program bound for the screen names
            // it; a program that bound none is told the timing alone.
            if let Ok(client) = display.get_client(object.clone()) {
                for output in screen.client_outputs(&client) {
                    self.send(display, clock::OUTPUT, vec![Argument::Object(output.id())]);
                }
            }
            self.screen = Some(screen.clone());
        }
        if timed {
            let Timing { refresh_ns, lead_ns, flags } = timing;
            let args = [refresh_ns, lead_ns, flags].map(Argument::Uint);
            self.send(display, clock::TIMING, args.into());
            self.told = Some(timing);
        }
        if sized {
            self.send(display, clock::SCREEN_SIZE, [size.0, size.1].map(Argument::Uint).into());
            self.sized = Some(size);
        }
        self.send(display, clock::DONE, Vec::new());
    }
}

/// What the frame clock says of one screen: its timing, and its size in
/// pixels.
pub type Beat = (Output, Timing, (u32, u32));

/// Tells each window's program what changed of its frame clock: the
/// screen most of the window is on, and that screen's timing and size
/// from `beats`. A window on no screen is told nothing until it is on
/// one. desktopd is told so of each of its `panels`.
pub fn settle(windows: &Windows, panels: &mut Surfaces, display: &DisplayHandle, beats: &[Beat]) {
    let beat = |screen: &Output| beats.iter().find(|(output, ..)| output == screen);
    for framed in windows.stacked() {
        let Some(clock) = Clock::of(&framed.window) else { continue };
        let Some(screen) = windows.main_screen(&framed.window) else { continue };
        let Some((_, timing, size)) = beat(screen) else { continue };
        clock.borrow_mut().settle(display, screen, *timing, *size);
    }
    for panel in panels.all_mut() {
        let screen = panel.screen().clone();
        let Some((_, timing, size)) = beat(&screen) else { continue };
        panel.clock.settle(display, &screen, *timing, *size);
    }
}

/// Has `with` do something with the clock of the window or of the panel
/// whose own surface is `surface`, and returns what it does: nothing if
/// neither is there. A window has a clock from when `with` first sees it.
fn with_clock<T>(
    shell: &mut Shell,
    surface: &WlSurface,
    with: impl FnOnce(&mut Clock) -> T,
) -> Option<T> {
    if let Some(window) = shell.window_with(surface) {
        let clock = window.user_data().get_or_insert(|| RefCell::new(Clock::default()));
        return Some(with(&mut clock.borrow_mut()));
    }
    Some(with(&mut shell.desktopd.surfaces.of_mut(surface)?.clock))
}

/// Tells the program of `window` that the window will likely be shown
/// soon, if it bound version 2 and the window is suspended. Returns
/// whether it was told.
pub fn about_to_show(display: &DisplayHandle, window: &Window) -> bool {
    let Some(clock) = Clock::of(window) else { return false };
    let clock = clock.borrow();
    let suspended = window.toplevel().is_some_and(|toplevel| {
        toplevel.with_pending_state(|state| state.states.contains(State::Suspended))
    });
    if !clock.has_hints() || !suspended {
        return false;
    }
    clock.send(display, clock::ABOUT_TO_SHOW, Vec::new());
    true
}

/// Tells the program of `window`, if it bound version 2, that the show
/// the last [`about_to_show`] foretold will not come.
pub fn show_canceled(display: &DisplayHandle, window: &Window) {
    let Some(clock) = Clock::of(window) else { return };
    let clock = clock.borrow();
    if clock.has_hints() {
        clock.send(display, clock::SHOW_CANCELED, Vec::new());
    }
}

/// The global, and each program's bound manager: a manager keeps
/// nothing.
#[derive(Debug)]
struct Manager;

/// A program's frame clock for the window or the panel whose own surface
/// is `surface`, or for none: the window was gone when it was made.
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
        if !matches!(get_role(&surface), Some(XDG_TOPLEVEL_ROLE | ROLE)) {
            let said = c"the surface is not an xdg_toplevel's".to_owned();
            handle.post_error(request.sender_id, manager::ROLE, said);
            return None;
        }
        // A surface keeps its role after its toplevel is destroyed: a
        // clock asked for then has no window, and does nothing.
        let version = handle.object_info(request.sender_id.clone()).map_or(1, |info| info.version);
        let taken = with_clock(shell, &surface, |clock| {
            if clock.is_kept() {
                return false;
            }
            // Told at the next settle, once the window is on a screen.
            *clock = Clock { object: Some(object.clone()), version, ..Clock::default() };
            true
        });
        if taken == Some(false) {
            let said = c"the surface has a frame clock already".to_owned();
            handle.post_error(request.sender_id, manager::ALREADY, said);
            return None;
        }
        // A panel that nobody sees is told so once it animates.
        shell.settle_unseen_panels();
        Some(Arc::new(Object { surface: taken.map(|_| surface) }))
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
        let Some(surface) = &self.surface else { return };
        // A surface may have become another window's since; that
        // window's clock is not this one. With neither window nor panel
        // there is no clock to let go of.
        let _ = with_clock(shell, surface, |clock| {
            if clock.object.as_ref() == Some(&object) {
                *clock = Clock::default();
            }
        });
    }
}
