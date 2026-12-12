// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a test asked of the desktop's input (`dukovo_test_input_v1`,
//! ADR 1039), done through the calls a device's input makes: the same
//! chords, the same choice of the window that has the keyboard and the
//! same rules for the pointer apply as to a person's.
//!
//! Only a windowd built with the feature `test-input` has this module.
//! The times are windowd's own, as the monotonic clock has them.

use input::abi::{KEY_LEFTSHIFT, KEY_RIGHTALT};
use smithay::backend::renderer::Bind;
use smithay::backend::renderer::pixman::PixmanRenderer;
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::utils::Point;
use sysapi::time::monotonic_ns;
use window_protocols::test_input::Axis;

use super::Desktop;
use crate::keys;
use crate::link::Link;
use crate::test_input::Input;

/// How many 120ths of a notch a click of a wheel turns.
const CLICK: i32 = 120;

impl<L: Link> Desktop<L>
where
    PixmanRenderer: Bind<L::Pixels>,
{
    /// Does what the tests asked for since this was last called, in the
    /// order they asked.
    pub(super) fn drive(&mut self) {
        for (object, input) in self.shell.test_input.take_asked() {
            let now = monotonic_ns();
            match input {
                Input::Key { code, pressed } => self.key(now, code, pressed),
                Input::Text(text) => self.type_text(now, &object, &text),
                Input::Pointer { x, y } => self.steer(now, Point::from((x, y))),
                Input::Button { code, pressed } => self.button(now, code, pressed),
                Input::Scroll { axis: Axis::Vertical, clicks } => {
                    self.wheel(now, clicks.saturating_mul(CLICK), 0);
                }
                Input::Scroll { axis: Axis::Horizontal, clicks } => {
                    self.wheel(now, 0, clicks.saturating_mul(CLICK));
                }
            }
        }
    }

    /// Types `text` with the person's layout: each character's key goes
    /// down and up, with Shift and AltGr held where the layout needs
    /// them. If a character has no key, none of the text is typed, and
    /// the test that asked has its connection ended with the error
    /// `untypable`.
    fn type_text(&mut self, time_ns: u64, object: &ObjectId, text: &str) {
        let Some(keyboard) = self.shell.seat.get_keyboard() else { return };
        let caps = keyboard.modifier_state().caps_lock;
        let typed: Vec<(u16, bool, bool)> = text
            .chars()
            .map(|c| keys::key_typing(&self.typing, c, caps).ok_or(c))
            .collect::<Result<_, char>>()
            .unwrap_or_else(|c| {
                self.shell.test_input.untypable(object, c);
                Vec::new()
            });
        for (code, shift, altgr) in typed {
            let held = [(shift, KEY_LEFTSHIFT), (altgr, KEY_RIGHTALT)];
            let held = held.into_iter().filter(|(held, _)| *held).map(|(_, code)| code);
            let down: Vec<u16> = held.chain([code]).collect();
            for &code in &down {
                self.key(time_ns, code, true);
            }
            for &code in down.iter().rev() {
                self.key(time_ns, code, false);
            }
        }
    }
}
