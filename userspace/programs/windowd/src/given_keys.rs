// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A program that asks for the desktop's keys too, while its window has the
//! keyboard (`zwp_keyboard_shortcuts_inhibit_manager_v1`, ADR 1213).
//!
//! The desktop takes its keys before a program sees them, so a page that
//! waits for the keys a person wants for something would never hear of
//! Super+E, and neither does a window that shows another computer. Such a
//! program asks for one of its surfaces, and from then on every key goes to
//! it while that surface has the keyboard, but for those a person gets out of
//! trouble with (`desktop_keys::Change::Never`), the secure key and the
//! screen reader's.
//!
//! Nobody is asked first: a program outside a sandbox can do all a person
//! can, and it hears no key but those pressed at its own window. A press of
//! the pointer elsewhere leaves it, and Super+Escape gives the desktop its
//! keys back until the person comes back to the program: from another window,
//! or with a press of the pointer in its own. What the program asks until then
//! waits as well, whichever of its windows it asks for: one that asked again
//! as soon as it was told would have the keys before the person's next press,
//! and a person with no pointer could not leave it. A program in a sandbox is
//! not offered the protocol.

use smithay::input::Seat;
use smithay::reexports::wayland_protocols::wp::keyboard_shortcuts_inhibit::zv1::server::zwp_keyboard_shortcuts_inhibit_manager_v1::ZwpKeyboardShortcutsInhibitManagerV1;
use smithay::reexports::wayland_protocols::wp::keyboard_shortcuts_inhibit::zv1::server::zwp_keyboard_shortcuts_inhibitor_v1::ZwpKeyboardShortcutsInhibitorV1;
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{
    Client, DataInit, DisplayHandle, GlobalDispatch, New, Resource, delegate_dispatch,
};
use smithay::wayland::keyboard_shortcuts_inhibit::{
    KeyboardShortcutsInhibitHandler, KeyboardShortcutsInhibitState, KeyboardShortcutsInhibitor,
    KeyboardShortcutsInhibitorSeat, KeyboardShortcutsInhibitorUserData,
};

use crate::clients::Peer;
use crate::shell::Shell;

/// Who asked for every key, and whom the person took them back from.
#[derive(Debug)]
pub struct GivenKeys {
    /// Kept for as long as programs may ask.
    asked: KeyboardShortcutsInhibitState,
    /// The program that the person took the keys back from, until they come
    /// back to it. It had the keyboard then, so there is one at the most.
    taken_from: Option<ClientId>,
}

/// The program of `surface`, if it is there yet.
fn program_of(surface: &WlSurface) -> Option<ClientId> {
    surface.client().map(|client| client.id())
}

impl GivenKeys {
    /// Offers the protocol on `display`, for as long as this is kept.
    pub fn offer(display: &DisplayHandle) -> GivenKeys {
        let asked = KeyboardShortcutsInhibitState::new::<Shell>(display);
        GivenKeys { asked, taken_from: None }
    }

    /// Whether the person took the keys back from the program of `surface`,
    /// and did not come back to it.
    fn is_taken(&self, surface: &WlSurface) -> bool {
        self.taken_from.is_some() && self.taken_from == program_of(surface)
    }

    /// Gives the desktop its keys back while `surface` has the keyboard of
    /// `seat`, until the person comes back to its program, which is told.
    pub fn take_back(&mut self, seat: &Seat<Shell>, surface: &WlSurface) {
        self.taken_from = program_of(surface);
        self.keyboard_with(seat, Some(surface));
    }

    /// The person pressed the pointer in `surface`, by which they come back
    /// to its program.
    pub fn pressed_in(&mut self, surface: &WlSurface) {
        if self.is_taken(surface) {
            self.taken_from = None;
        }
    }

    /// The keyboard of `seat` is with `surface`, or with none: another
    /// program's is the end of what the person took back. What `surface` asked
    /// for is given it or taken, and its program is told.
    pub fn keyboard_with(&mut self, seat: &Seat<Shell>, surface: Option<&WlSurface>) {
        if !surface.is_some_and(|surface| self.is_taken(surface)) {
            self.taken_from = None;
        }
        let asked = surface.and_then(|on| seat.keyboard_shortcuts_inhibitor_for_surface(on));
        match asked {
            Some(asked) if self.taken_from.is_some() && asked.is_active() => asked.inactivate(),
            Some(asked) if self.taken_from.is_none() && !asked.is_active() => asked.activate(),
            _ => {}
        }
    }
}

/// Whether the program of `surface` has every key while the surface has the
/// keyboard of `seat`.
pub fn wants(seat: &Seat<Shell>, surface: &WlSurface) -> bool {
    let asked = seat.keyboard_shortcuts_inhibitor_for_surface(surface);
    asked.is_some_and(|asked| asked.is_active())
}

impl GlobalDispatch<ZwpKeyboardShortcutsInhibitManagerV1, ()> for Shell {
    fn bind(
        _shell: &mut Shell,
        _display: &DisplayHandle,
        _client: &Client,
        manager: New<ZwpKeyboardShortcutsInhibitManagerV1>,
        (): &(),
        init: &mut DataInit<'_, Shell>,
    ) {
        init.init(manager, ());
    }

    fn can_view(client: Client, (): &()) -> bool {
        Peer::of(&client).app().is_none()
    }
}

impl KeyboardShortcutsInhibitHandler for Shell {
    fn keyboard_shortcuts_inhibit_state(&mut self) -> &mut KeyboardShortcutsInhibitState {
        &mut self.given_keys.asked
    }

    fn new_inhibitor(&mut self, asked: KeyboardShortcutsInhibitor) {
        if !self.given_keys.is_taken(asked.wl_surface()) {
            asked.activate();
        }
    }
}

delegate_dispatch!(Shell: [ZwpKeyboardShortcutsInhibitManagerV1: ()] => KeyboardShortcutsInhibitState);
delegate_dispatch!(Shell: [ZwpKeyboardShortcutsInhibitorV1: KeyboardShortcutsInhibitorUserData] => KeyboardShortcutsInhibitState);
