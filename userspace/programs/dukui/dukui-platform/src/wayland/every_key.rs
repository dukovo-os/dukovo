// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window server's own keys too, for a window that waits for the keys a
//! person wants for something
//! (`zwp_keyboard_shortcuts_inhibit_manager_v1`, ADR 1213). A window server
//! that does not offer it, as windowd offers it to no app in a sandbox, keeps
//! its keys, and the window hears the others.

use std::collections::BTreeMap;

use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop};
use wayland_protocols::wp::keyboard_shortcuts_inhibit::zv1::client::{
    zwp_keyboard_shortcuts_inhibit_manager_v1, zwp_keyboard_shortcuts_inhibitor_v1,
};

use super::Told;
use crate::{PlatformError, WindowId};

/// The windows that wait for a key, each with what it asked through.
#[derive(Debug, Default)]
pub(super) struct EveryKey {
    pub(super) manager:
        Option<zwp_keyboard_shortcuts_inhibit_manager_v1::ZwpKeyboardShortcutsInhibitManagerV1>,
    asked: BTreeMap<WindowId, zwp_keyboard_shortcuts_inhibitor_v1::ZwpKeyboardShortcutsInhibitorV1>,
}

impl EveryKey {
    /// The window `window` has its keys as any other, or is gone.
    pub(super) fn forget(&mut self, window: WindowId) {
        if let Some(asked) = self.asked.remove(&window) {
            asked.destroy();
        }
    }
}

impl Told {
    /// Asks for every key while `window` has the keyboard, if it `holds`
    /// them, or gives them back.
    pub(super) fn hold_keys(
        &mut self,
        window: WindowId,
        holds: bool,
        handle: &QueueHandle<Told>,
    ) -> Result<(), PlatformError> {
        let surface = &self.windows.get(&window).ok_or(PlatformError::NoWindow(window))?.surface;
        let seat: Option<&WlSeat> = self.seat.as_ref();
        if !holds {
            self.every_key.forget(window);
        } else if let (Some(manager), Some(seat)) = (&self.every_key.manager, seat) {
            let ask = || manager.inhibit_shortcuts(surface, seat, handle, ());
            self.every_key.asked.entry(window).or_insert_with(ask);
        }
        Ok(())
    }
}

delegate_noop!(Told: zwp_keyboard_shortcuts_inhibit_manager_v1::ZwpKeyboardShortcutsInhibitManagerV1);

impl Dispatch<zwp_keyboard_shortcuts_inhibitor_v1::ZwpKeyboardShortcutsInhibitorV1, ()> for Told {
    fn event(
        _told: &mut Told,
        _asked: &zwp_keyboard_shortcuts_inhibitor_v1::ZwpKeyboardShortcutsInhibitorV1,
        _event: zwp_keyboard_shortcuts_inhibitor_v1::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        // Whether it has them shows in the keys that come.
    }
}
