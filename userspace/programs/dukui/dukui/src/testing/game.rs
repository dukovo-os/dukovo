// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A game under test (sections 22.10 and 23.2 of the design): its loop by
//! itself ([`TestFrame`]), and in its app, where a [`TestApp`] presses keys
//! by their places and steps the loop's frames.

mod cost;
mod frame;
#[cfg(test)]
mod pointer_lock_tests;
#[cfg(test)]
mod replay_tests;
#[cfg(test)]
mod tests;

use std::time::Duration;

use dukui_platform::{
    Event, Key, KeyEvent, Modifiers, Named, PointerKind, PointerMotion, WindowId,
};

use super::TestApp;
use super::app::REFRESH;
use super::keyboard::{self, KeyboardLayout};
use crate::command::Commands;
use crate::widget::{KeyCode, KeySet};

pub use cost::{FrameCost, FrameCosts};
pub use frame::{FrameReport, TestFrame};

impl TestApp {
    /// Presses the key at `code` and lets it go, as a game's player does,
    /// and shows what came of it.
    pub fn press_code(&mut self, code: KeyCode) {
        self.send_code(code, &[true, false], false);
    }

    /// Presses the key at `code` and holds it until
    /// [`TestApp::release_code`].
    pub fn hold_code(&mut self, code: KeyCode) {
        self.send_code(code, &[true], false);
    }

    /// Has the key at `code`, which [`TestApp::hold_code`] holds, repeat once.
    #[cfg(test)]
    pub(crate) fn repeat_code(&mut self, code: KeyCode) {
        self.send_code(code, &[true], true);
    }

    /// Lets go of the key at `code`, which [`TestApp::hold_code`] holds.
    pub fn release_code(&mut self, code: KeyCode) {
        self.send_code(code, &[false], false);
    }

    /// Has the platform say that the key at `code` went down (`true`) or up,
    /// as `presses` has it, or repeats, while the keys held before stay so.
    fn send_code(&mut self, code: KeyCode, presses: &[bool], repeat: bool) {
        self.start();
        let time = self.input_time();
        let key = key_at(code, self.layout);
        let engine = self.engine_mut();
        let window = engine.window();
        let modifiers = held_by(engine.host.shown().keys_down());
        for &pressed in presses {
            let event = KeyEvent { window, modifiers, time, pressed, repeat, ..key.clone() };
            engine.host.platform_mut().push(Event::Key(event));
        }
        self.show();
    }

    /// Moves the mouse by `dx` and `dy` points, right and down. While a
    /// game's view holds the pointer
    /// ([`TestWindow::pointer_locked`](super::TestWindow::pointer_locked)),
    /// its loop hears how far the mouse went; else the pointer goes there
    /// from its last place in the window, or from the window's middle.
    pub fn move_pointer_by(&mut self, dx: f64, dy: f64) {
        self.start();
        let time = self.input_time();
        let engine = self.engine_mut();
        let window = engine.window();
        let modifiers = held_by(engine.host.shown().keys_down());
        if engine.host.platform().pointer_holder() == Some(window) {
            let motion = PointerMotion { window, by: (dx, dy), raw: (dx, dy), modifiers, time };
            engine.host.platform_mut().push(Event::Motion(motion));
        } else {
            let (x, y) = engine.host.shown().pointer_place();
            self.pointer(PointerKind::Move, (x + dx, y + dy), super::Modifiers::NONE);
        }
        self.show();
    }

    /// Moves every clock on by `frames` refreshes of a 60 Hz screen, as
    /// [`TestApp::advance`] does by a time: a game's loop that asks for
    /// frames draws one at each.
    pub fn advance_frames(&mut self, frames: usize) {
        self.start();
        for _ in 0..frames {
            let to_next = REFRESH - self.engine().animation % REFRESH;
            self.advance(Duration::from_nanos(to_next));
        }
    }

    /// The commands of the group `C` that the loops of the window's games
    /// sent, in order, since this was last asked or the app started.
    pub fn frame_sends<C: Commands>(&mut self) -> Vec<C> {
        self.start();
        let sent = self.engine_mut().host.take_loop_sends();
        sent.iter().filter_map(|act| act.command.as_any().downcast_ref().cloned()).collect()
    }
}

/// The modifiers that `keys`, held, are.
fn held_by(keys: &KeySet) -> Modifiers {
    let either = |left, right| keys.contains(left) || keys.contains(right);
    Modifiers {
        control: either(KeyCode::ControlLeft, KeyCode::ControlRight),
        shift: either(KeyCode::ShiftLeft, KeyCode::ShiftRight),
        alt: keys.contains(KeyCode::AltLeft),
        logo: either(KeyCode::MetaLeft, KeyCode::MetaRight),
        ..Modifiers::default()
    }
}

/// The press of the key at `code` as the platform says it, on a keyboard of
/// `layout`, but for its window, its time and the modifiers.
pub(crate) fn key_at(code: KeyCode, layout: KeyboardLayout) -> KeyEvent {
    let evdev = code.evdev();
    let latin = dukui_platform::keys::us_latin(evdev);
    let typed = layout.typed_at(evdev).or(latin);
    let key = match typed {
        Some(typed) => Key::Character(typed.to_string()),
        None => named_at(evdev).map_or(Key::Other(0), Key::Named),
    };
    KeyEvent {
        window: WindowId(0),
        key,
        code: evdev,
        text: typed.map(|typed| typed.to_string()),
        latin,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::default(),
        time: Duration::ZERO,
    }
}

/// The key with a name at `evdev`, if one with a name is there.
fn named_at(evdev: u32) -> Option<Named> {
    const NAMED: [Named; 24] = [
        Named::Escape,
        Named::Backspace,
        Named::Tab,
        Named::Enter,
        Named::Control,
        Named::Shift,
        Named::Alt,
        Named::Space,
        Named::CapsLock,
        Named::NumLock,
        Named::PrintScreen,
        Named::AltGraph,
        Named::Home,
        Named::Up,
        Named::PageUp,
        Named::Left,
        Named::Right,
        Named::End,
        Named::Down,
        Named::PageDown,
        Named::Insert,
        Named::Delete,
        Named::Pause,
        Named::Super,
    ];
    let functions = (1..=24).map(Named::F);
    NAMED.into_iter().chain(functions).find(|named| keyboard::named_code(*named) == evdev)
}
