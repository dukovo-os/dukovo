// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the desktop does for desktopd's panels and its pictures: it lays
//! them, gives a panel the keys that were held for it, and steps a panel
//! that slides and a picture that comes ([`crate::shell_protocol`], ADR 1202).

use smithay::backend::input::KeyState;
use smithay::backend::renderer::Bind;
use smithay::backend::renderer::pixman::PixmanRenderer;
use smithay::utils::SERIAL_COUNTER;

use super::{Desktop, ms};
use crate::constraints::{Held, Kind};
use crate::link::Link;
use crate::reader;
use crate::shell_protocol::surfaces::keyboard::Key;
use crate::windows::Under;

impl<L: Link> Desktop<L>
where
    PixmanRenderer: Bind<L::Pixels>,
{
    /// Lays the panels if something changed that decides where they lie,
    /// and gives a panel that has the keyboard what was held for it.
    pub(super) fn settle_panels(&mut self) {
        if self.shell.settle_panels() {
            self.boxes_follow();
        }
        if self.shell.held_keys_can_go() {
            self.give_held();
        }
        self.shell.settle_hiding(!self.held.is_empty());
    }

    /// What is left of a screen changed: the boxes windowd shows over the
    /// windows keep to it.
    fn boxes_follow(&mut self) {
        let dress = self.shell.windows.dress().clone();
        let on = self.shell.windows.on_at(self.banners.screen_at().to_f64());
        self.banners.on(&dress, on);
        let (windows, cards) = (&self.shell.windows, &mut self.shell.cards);
        cards.screens(&dress, |at| windows.on_at(at));
    }

    /// A button went down on `under`.
    pub(super) fn press_on_panels(&mut self, under: &Under) {
        // While a program has the pointer locked, a press is for it,
        // wherever the pointer was left.
        let locked = matches!(self.shell.held, Some(Held { kind: Kind::Locked { .. }, .. }));
        self.shell.pressed_on_panel(if locked { &Under::Nothing } else { under });
    }

    /// The key `key` went down or up and is no key of windowd's: it is
    /// held for a panel, or goes to the program that has the keyboard.
    pub(super) fn typed_on(&mut self, key: Key) {
        if self.shell.held_keys_are_due(key.time_ns) {
            self.give_held();
        }
        if let Some(key) = self.shell.hold(key) {
            self.give(key);
        }
    }

    /// Gives the keys that were held to the program that has the keyboard,
    /// in their order, each with the modifiers that were down with it.
    fn give_held(&mut self) {
        let keys = self.shell.take_held();
        let Some(keyboard) = self.shell.seat.get_keyboard() else { return };
        // What the program was told as it was given the keyboard.
        let mut told = keyboard.modifier_state();
        for key in keys {
            if !key.modifies && key.modifiers != told {
                self.shell.tell_modifiers(key.modifiers);
            }
            self.give(Key { modifies: false, ..key });
            if key.modifies {
                self.shell.tell_modifiers(key.modifiers);
            }
            told = key.modifiers;
        }
        if told != keyboard.modifier_state() {
            self.shell.tell_modifiers(keyboard.modifier_state());
        }
    }

    /// Gives `key` to the program that has the keyboard.
    fn give(&mut self, key: Key) {
        let Some(keyboard) = self.shell.seat.get_keyboard() else { return };
        let Key { time_ns, code, xkb, pressed, again, modifies, .. } = key;
        // Of which a screen reader hears no more than what the key may
        // have done.
        if pressed && let Some(went) = reading::Typed::of(code) {
            self.shell.reader.typed(match went {
                reading::Typed::Stop => reader::Went::Stop,
                reading::Typed::Character => reader::Went::Character,
                reading::Typed::Line => reader::Went::Line,
                reading::Typed::Other => reader::Went::Other,
            });
        }
        let serial = SERIAL_COUNTER.next_serial();
        let focus = keyboard.current_focus();
        self.shell.stamps.keys(focus.as_ref(), time_ns);
        if pressed {
            self.pressed_for(focus.as_ref(), time_ns);
            self.shell.typed.pressed(code, again, focus.as_ref(), serial.into());
        }
        self.sent_input(focus.as_ref(), serial.into(), pressed);
        let state = if pressed { KeyState::Pressed } else { KeyState::Released };
        keyboard.input_forward(&mut self.shell, xkb, state, serial, ms(time_ns), modifies);
    }

    /// When something of the panels or the pictures is due that no
    /// program and no input brings about, on the monotonic clock.
    pub(super) fn panels_due(&self) -> Option<u64> {
        let desktopd = &self.shell.desktopd;
        let surfaces = &desktopd.surfaces;
        let due = [surfaces.keys_due(), surfaces.hiding_due(), desktopd.wallpapers.due()];
        due.into_iter().flatten().min()
    }

    /// Does what of that is due at `now_ns`. Returns whether a picture
    /// comes or a panel slides, and is due another frame.
    pub(super) fn panels_step(&mut self, now_ns: u64) -> bool {
        if self.shell.held_keys_are_due(now_ns) {
            self.give_held();
        }
        let slides = self.shell.step_hiding(now_ns);
        if slides {
            self.settle();
        }
        slides | self.shell.desktopd.wallpapers.step(now_ns)
    }

    /// What windowd does as it sends desktopd, at `now_ns`, a key that
    /// opens a panel.
    #[cfg(test)]
    pub fn hold_keys(&mut self, now_ns: u64) {
        self.shell.hold_keys(now_ns);
    }
}
