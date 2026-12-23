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
//! keys back until the program asks anew. A program in a sandbox is not
//! offered the protocol.

use smithay::input::Seat;
use smithay::reexports::wayland_protocols::wp::keyboard_shortcuts_inhibit::zv1::server::zwp_keyboard_shortcuts_inhibit_manager_v1::ZwpKeyboardShortcutsInhibitManagerV1;
use smithay::reexports::wayland_protocols::wp::keyboard_shortcuts_inhibit::zv1::server::zwp_keyboard_shortcuts_inhibitor_v1::ZwpKeyboardShortcutsInhibitorV1;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{
    Client, DataInit, DisplayHandle, GlobalDispatch, New, delegate_dispatch,
};
use smithay::wayland::keyboard_shortcuts_inhibit::{
    KeyboardShortcutsInhibitHandler, KeyboardShortcutsInhibitState, KeyboardShortcutsInhibitor,
    KeyboardShortcutsInhibitorSeat, KeyboardShortcutsInhibitorUserData,
};

use crate::clients::Peer;
use crate::shell::Shell;

/// Offers the protocol on `display`, for as long as what it returns is kept.
pub fn offer(display: &DisplayHandle) -> KeyboardShortcutsInhibitState {
    KeyboardShortcutsInhibitState::new::<Shell>(display)
}

/// Whether the program of `surface` asked for every key while the surface
/// has the keyboard of `seat`.
pub fn wants(seat: &Seat<Shell>, surface: &WlSurface) -> bool {
    let asked = seat.keyboard_shortcuts_inhibitor_for_surface(surface);
    asked.is_some_and(|asked| asked.is_active())
}

/// Gives the desktop its keys back while `surface` has the keyboard of
/// `seat`, until its program asks for them anew. The program is told.
pub fn take_back(seat: &Seat<Shell>, surface: &WlSurface) {
    if let Some(asked) = seat.keyboard_shortcuts_inhibitor_for_surface(surface) {
        asked.inactivate();
    }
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
        &mut self.given_keys
    }

    fn new_inhibitor(&mut self, asked: KeyboardShortcutsInhibitor) {
        asked.activate();
    }
}

delegate_dispatch!(Shell: [ZwpKeyboardShortcutsInhibitManagerV1: ()] => KeyboardShortcutsInhibitState);
delegate_dispatch!(Shell: [ZwpKeyboardShortcutsInhibitorV1: KeyboardShortcutsInhibitorUserData] => KeyboardShortcutsInhibitState);
