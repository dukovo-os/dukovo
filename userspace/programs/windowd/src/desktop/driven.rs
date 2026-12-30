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
use smithay::backend::input::AxisSource;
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

/// The most clicks a request turns a wheel by, either way: more would
/// not fit the 120ths of a notch in an `i32`, and the opposite of the
/// least would not fit it at all.
const CLICKS_MOST: i32 = i32::MAX / CLICK;

/// The 120ths of a notch that `clicks` turn, as many as fit.
fn notches(clicks: i32) -> i32 {
    clicks.clamp(-CLICKS_MOST, CLICKS_MOST) * CLICK
}

impl<L: Link> Desktop<L>
where
    PixmanRenderer: Bind<L::Pixels>,
{
    /// Does what the tests asked for since this was last called, in the
    /// order they asked.
    pub(super) fn drive(&mut self) {
        // A test whose connection was ended has the rest of what it asked
        // for dropped: the window server would not have read it.
        let mut ended: Vec<ObjectId> = Vec::new();
        for (object, input) in self.shell.test_input.take_asked() {
            if ended.contains(&object) {
                continue;
            }
            let now = monotonic_ns();
            match input {
                Input::Key { code, pressed } => {
                    // No picture is taken for it: one is the person's to
                    // ask for.
                    self.picturing.driven = true;
                    self.key(now, code, pressed);
                    self.picturing.driven = false;
                }
                Input::Text(text) => {
                    if !self.type_text(now, &object, &text) {
                        ended.push(object);
                    }
                }
                Input::Pointer { x, y } => self.steer(now, Point::from((x, y))),
                Input::Button { code, pressed } => self.button(now, code, pressed),
                Input::Scroll { axis: Axis::Vertical, clicks } => {
                    self.wheel(now, notches(clicks), 0);
                }
                Input::Scroll { axis: Axis::Horizontal, clicks } => {
                    self.wheel(now, 0, notches(clicks));
                }
                Input::Compose { text, begin, end } => {
                    self.shell.text_input.preedit(&text, begin, end);
                }
                Input::Commit(text) => self.shell.text_input.commit_text(&text),
                Input::DeleteAround { before, after } => {
                    self.shell.text_input.delete_around(before, after);
                }
                Input::Power(state) => self.power(state),
                Input::Fingers { dx, dy } if dx == 0.0 && dy == 0.0 => {
                    // windowd goes on scrolling only for a touchpad,
                    // whose motion it has; a test has none to go on from.
                    self.scroll_stopped(now, AxisSource::Finger);
                }
                Input::Fingers { dx, dy } => self.scrolled(now, AxisSource::Finger, dx, dy),
                Input::Mouse { dx, dy } => self.moved(now, dx, dy),
                Input::Frames => {
                    let tally = self.screens.take_tally();
                    self.shell.test_input.say_frames(&object, tally);
                }
            }
        }
    }

    /// Types `text` with the person's layout: each character's key goes
    /// down and up, with Shift and AltGr held where the layout needs
    /// them. If a character has no key, none of the text is typed, and
    /// the test that asked has its connection ended with the error
    /// `untypable`. Returns whether the text was typable.
    fn type_text(&mut self, time_ns: u64, object: &ObjectId, text: &str) -> bool {
        let Some(keyboard) = self.shell.seat.get_keyboard() else { return true };
        let caps = keyboard.modifier_state().caps_lock;
        let typed: Result<Vec<(u16, bool, bool)>, char> =
            text.chars().map(|c| keys::key_typing(&self.typing, c, caps).ok_or(c)).collect();
        let typed = match typed {
            Ok(typed) => typed,
            Err(untypable) => {
                self.shell.test_input.untypable(object, untypable);
                return false;
            }
        };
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
        true
    }
}
