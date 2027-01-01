// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the desktop does for desktopd's panels and its pictures: it lays
//! them, gives a panel the keys that were held for it, steps a panel that
//! slides and a picture that comes, and has the small pictures of windows
//! drawn ([`crate::shell_protocol`], ADR 1202).

use smithay::backend::input::KeyState;
use smithay::backend::renderer::Bind;
use smithay::backend::renderer::pixman::PixmanRenderer;
use smithay::desktop::Window;
use smithay::input::keyboard::{ModifiersState, SerializedMods};
use smithay::output::Output;
use smithay::reexports::wayland_server::Resource;
use smithay::utils::{Logical, Rectangle, SERIAL_COUNTER};
use sysapi::time::monotonic_ns;

use super::{Desktop, ms};
use crate::clients::Peer;
use crate::constraints::{Held, Kind};
use crate::copies::sources::Sources;
use crate::copies::{Asked, Of};
use crate::keys;
use crate::link::Link;
use crate::presses::Sent;
use crate::reader;
use crate::scene::Live;
use crate::scene::desk::at_rest;
use crate::screens::Failed;
use crate::shell_protocol::Desktopd;
use crate::shell_protocol::surfaces::keyboard::Key;
use crate::windows::Under;

/// The Paste key's Linux code.
const KEY_PASTE: u16 = 135;

/// What XKB's codes are more than Linux's.
const XKB_FROM: u32 = 8;

/// `held` without the modifiers that are held down: those that are locked,
/// and the layout, stay.
fn let_go(held: ModifiersState) -> ModifiersState {
    let ModifiersState { caps_lock, num_lock, serialized, .. } = held;
    let serialized = SerializedMods { depressed: 0, latched: 0, ..serialized };
    ModifiersState { caps_lock, num_lock, serialized, ..ModifiersState::default() }
}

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
    pub(super) fn give_held(&mut self) {
        let keys = self.shell.take_held();
        self.give_all(keys);
    }

    /// The keys that were held for the panel of a switch are nobody's. The
    /// program that has the keyboard hears of the modifiers among them, and
    /// of the release of what it was told went down.
    pub(super) fn drop_held(&mut self) {
        let mut keys = self.shell.take_held();
        let mut down: Vec<u16> = Vec::new();
        keys.retain(|key| {
            let was = down.iter().position(|code| *code == key.code);
            match (keys::modifier(key.code), key.pressed, was) {
                (true, ..) | (false, false, None) => true,
                (false, true, None) => {
                    down.push(key.code);
                    false
                }
                (false, true, Some(_)) => false,
                (false, false, Some(at)) => {
                    down.swap_remove(at);
                    false
                }
            }
        });
        self.give_all(keys);
        // Those that are down still go up unheard as well.
        self.kept.extend(down);
    }

    /// Gives `keys` to the program that has the keyboard, as
    /// [`Desktop::give_held`] does.
    fn give_all(&mut self, keys: Vec<Key>) {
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

    /// Gives the press of Paste that the person asked the desktop for, if it
    /// is due, to the program that has the keyboard: the one it is for, and
    /// never one that runs as the administrator. It comes with no modifier,
    /// whatever the person holds down of the keys they asked with.
    pub(super) fn settle_paste(&mut self) {
        let Some(program) = self.shell.desktopd.copies.take_press() else { return };
        let Some(keyboard) = self.shell.seat.get_keyboard() else { return };
        let client = keyboard.current_focus().and_then(|focus| focus.client());
        let its = client.filter(|its| its.id() == program);
        if self.locked || its.is_none_or(|its| Peer::of(&its).who.kind.elevated()) {
            return;
        }
        let held = keyboard.modifier_state();
        self.shell.tell_modifiers(let_go(held));
        for pressed in [true, false] {
            self.give(Key {
                time_ns: monotonic_ns(),
                code: KEY_PASTE,
                xkb: (u32::from(KEY_PASTE) + XKB_FROM).into(),
                pressed,
                again: false,
                modifiers: let_go(held),
                modifies: false,
                // It is windowd's own, and no press for a picture.
                driven: true,
            });
        }
        self.shell.tell_modifiers(held);
    }

    /// Gives `key` to the program that has the keyboard.
    fn give(&mut self, key: Key) {
        let Some(keyboard) = self.shell.seat.get_keyboard() else { return };
        let Key { time_ns, code, xkb, pressed, again, modifies, driven, .. } = key;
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
        // One that was held comes when other input may be under way.
        let now = std::mem::replace(&mut self.shell.clipboard.inputs.driven, driven);
        self.sent_input(focus.as_ref(), serial.into(), Sent::Key { code, pressed });
        self.shell.clipboard.inputs.driven = now;
        let state = if pressed { KeyState::Pressed } else { KeyState::Released };
        keyboard.input_forward(&mut self.shell, xkb, state, serial, ms(time_ns), modifies);
    }

    /// When something of the panels or the pictures is due that no
    /// program and no input brings about, on the monotonic clock.
    pub(super) fn panels_due(&self) -> Option<u64> {
        let desktopd = &self.shell.desktopd;
        let surfaces = &desktopd.surfaces;
        let due = [
            surfaces.keys_due(),
            surfaces.hiding_due(),
            surfaces.copies.due(),
            desktopd.wallpapers.due(),
        ];
        due.into_iter().flatten().min()
    }

    /// Does what of that is due at `now_ns`. Returns whether a picture
    /// comes or a panel slides, and is due another frame.
    pub(super) fn panels_step(&mut self, now_ns: u64) -> bool {
        if self.shell.held_keys_are_due(now_ns) {
            self.give_held();
        }
        if self.shell.desktopd.surfaces.copies.wake(now_ns) {
            self.screens.stale();
        }
        let slides = self.shell.step_hiding(now_ns);
        if slides {
            self.settle();
        }
        slides | self.shell.desktopd.wallpapers.step(now_ns)
    }

    /// Has the small pictures be there that the screens show which draw a
    /// frame at `now_ns`: those in the panels, those of the windows that are
    /// `offered`, with where each lies on the desktop, those on the card that
    /// the person picks what an app gets with, which are `live`, and those in
    /// the place of windows that a view shows small.
    ///
    /// # Errors
    ///
    /// What the renderer fails with.
    pub(super) fn renew_copies(
        &mut self,
        offered: &[(Window, Rectangle<i32, Logical>)],
        live: Option<&Live>,
        now_ns: u64,
    ) -> Result<(), Failed> {
        let screens = self.screens.drawn_at(now_ns);
        let windows = &self.shell.windows;
        let Desktopd { surfaces, wallpapers, .. } = &mut self.shell.desktopd;
        let mut asked = surfaces.asks(&screens);
        for (window, place) in offered {
            let shows = |screen: &&Output| {
                windows.space.output_geometry(screen).is_some_and(|area| area.overlaps(*place))
            };
            let on = |screen| Asked::on(screen, Of::Window(window.clone()), place.size);
            asked.extend(screens.iter().filter(shows).map(on));
        }
        if let Some(live) = live {
            let on = windows.space.output_under(live.on.at.to_f64()).next();
            let on = screens.iter().filter(|screen| Some(*screen) == on);
            asked.extend(on.flat_map(|screen| live.asked(screen)).map(|(asked, ..)| asked));
        }
        for screen in screens.iter().filter(|_| windows.views.scenes.any()) {
            let stack = windows.stack_on(&screen.name());
            asked.extend(stack.windows().filter_map(|placed| at_rest(screen, placed)));
        }
        let sources = Sources { windows, wallpapers };
        surfaces.copies.renew(&mut self.renderer, sources, (&screens, asked), now_ns)
    }

    /// Draws anew what changed of the small pictures, once the frames of
    /// `now_ns` are on their way. The screens are due another if any was.
    ///
    /// # Errors
    ///
    /// What the renderer fails with.
    pub(super) fn freshen_copies(&mut self, now_ns: u64) -> Result<(), Failed> {
        let Desktopd { surfaces, wallpapers, .. } = &mut self.shell.desktopd;
        let sources = Sources { windows: &self.shell.windows, wallpapers };
        if surfaces.copies.freshen(&mut self.renderer, sources, now_ns)? {
            self.screens.stale();
        }
        Ok(())
    }

    /// How many small pictures are kept, and how many of them have something
    /// to show.
    #[cfg(test)]
    pub fn copies(&self) -> (usize, usize) {
        self.shell.desktopd.surfaces.copies.count()
    }

    /// What windowd does as it sends desktopd, at `now_ns`, a key that
    /// opens a panel.
    #[cfg(test)]
    pub fn hold_keys(&mut self, now_ns: u64) {
        self.shell.hold_keys(now_ns);
    }
}
