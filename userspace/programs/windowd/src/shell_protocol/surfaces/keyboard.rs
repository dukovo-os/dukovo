// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which panel has the keyboard, and when a panel is told that the
//! person is done with it.
//!
//! A panel that can have the keyboard has it from a press on it, or once
//! it shows after desktopd asked for it on the strength of something the
//! person did. The window the person works in stays that: its frame looks
//! as before, and it has the keyboard again when the panel goes, shows no
//! more or cannot have it any longer. A window that opens or closes by
//! itself meanwhile takes nothing from a panel, nor from one that is about
//! to show; one the person goes to does.
//!
//! **What is typed early.** Between the key that opens a menu and the
//! menu's first frame the person may be typing already. Those keys are
//! held ([`Shell::hold_keys`]) and given to the panel, in their order and
//! with the modifiers that were down, once it has the keyboard, or to
//! whoever has it when [`HOLD_NS`] have passed.
//!
//! The panel of a switch between the windows that is held
//! ([`crate::drives::switching`]) is waited for as long as the switch says,
//! and no window has a key that was typed for it: a letter that chooses
//! among the windows is no letter of the text in one.

use std::borrow::Cow;

use smithay::input::keyboard::{KeyboardTarget, Keycode, ModifiersState};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{IsAlive, SERIAL_COUNTER};
use smithay::wayland::seat::WaylandFocus;
use window_protocols::shell::surface;

use super::super::HANGS_NS;
use super::super::send;
use super::super::serials::Use;
use crate::shell::Shell;
use crate::windows::Under;
use sysapi::time::monotonic_ns;

/// How long keys are held for a panel that is to have the keyboard, in
/// nanoseconds: a quarter of a second, in which a menu that is ready
/// shows, and after which a person wonders where their letters are.
const HOLD_NS: u64 = 250_000_000;

/// How long after the person asked for a panel it has the keyboard as it
/// shows, in nanoseconds: one that comes later than this takes the keyboard
/// from whatever the person does by then, and has it from a press alone.
const COMES_WITHIN_NS: u64 = 2_000_000_000;

/// How many presses and releases are held at the most: far more than a
/// person makes in [`HOLD_NS`], or in the second that a switch between the
/// windows waits for its panel, and few enough to give at once.
const HELD_MOST: usize = 64;

/// A key that went down or up and that is no key of windowd's.
#[derive(Clone, Copy, Debug)]
pub struct Key {
    /// When, on the monotonic clock.
    pub time_ns: u64,
    /// Its Linux code, and XKB's.
    pub code: u16,
    /// See `code`.
    pub xkb: Keycode,
    /// Whether it went down.
    pub pressed: bool,
    /// Whether it was down before.
    pub again: bool,
    /// The modifiers that are down with it, and whether it changed them.
    pub modifiers: ModifiersState,
    /// See `modifiers`.
    pub modifies: bool,
    /// Whether a program that drives the desktop sent it, and no device.
    pub driven: bool,
}

/// The keys that are held for a panel.
#[derive(Debug)]
struct Hold {
    /// Until when, or for as long as a switch between the windows waits for
    /// its panel.
    until_ns: Option<u64>,
    keys: Vec<Key>,
    /// Whether they can go: a panel has the keyboard, or there are as
    /// many as are held.
    over: bool,
}

/// Which panel has the keyboard.
#[derive(Debug, Default)]
pub struct Keys {
    /// The panel that has it.
    has: Option<WlSurface>,
    /// The panel that is to have it once it shows, and until when it may.
    asked: Option<(WlSurface, u64)>,
    /// The panel of the switch between the windows, from when it has the
    /// keyboard for it.
    switcher: Option<WlSurface>,
    hold: Option<Hold>,
}

impl Keys {
    /// Whether the keys that are held are to go at `now_ns`.
    fn are_due(&self, now_ns: u64) -> bool {
        let is_time = |hold: &Hold| hold.until_ns.is_some_and(|until| until <= now_ns);
        self.hold.as_ref().is_some_and(|hold| hold.over || is_time(hold))
    }

    /// Whether the panel of `surface` has the keyboard, or is to have it.
    pub(super) fn are_for(&self, surface: &WlSurface) -> bool {
        let asked = self.asked.as_ref().map(|(asked, _)| asked);
        [self.has.as_ref(), asked].contains(&Some(surface))
    }

    /// When keys that are held go, if any are.
    pub fn due(&self) -> Option<u64> {
        let hold = self.hold.as_ref().filter(|hold| !hold.keys.is_empty())?;
        if hold.over { Some(0) } else { hold.until_ns }
    }
}

impl super::Surfaces {
    /// When keys that are held for a panel go to whoever has the
    /// keyboard, on the monotonic clock.
    pub fn keys_due(&self) -> Option<u64> {
        self.keys.due()
    }

    /// The person asked for a panel longer ago than it may take to show.
    #[cfg(test)]
    pub fn keys_are_late(&mut self) {
        if let Some((_, until_ns)) = &mut self.keys.asked {
            *until_ns = 0;
        }
    }
}

impl Shell {
    /// The panel that has the keyboard, which its popups may have for it.
    pub fn panel_with_keys(&self) -> Option<&WlSurface> {
        self.desktopd.surfaces.keys.has.as_ref()
    }

    /// Whether the panel that has the keyboard shows until the person is
    /// done with it, as a menu does.
    pub fn menu_has_keys(&self) -> bool {
        let surfaces = &self.desktopd.surfaces;
        let panel = surfaces.keys.has.as_ref().and_then(|surface| surfaces.of(surface));
        panel.is_some_and(|panel| panel.now.dismiss)
    }

    /// Whether a panel that the person opened is to have the keyboard, and
    /// does not show yet.
    pub fn menu_is_to_have_keys(&self) -> bool {
        let asked = self.desktopd.surfaces.keys.asked.as_ref();
        asked.is_some_and(|(_, until_ns)| monotonic_ns() < *until_ns)
    }

    /// desktopd was sent at `now_ns` a key that opens a panel: what the
    /// person types from now on is held for it, for [`HOLD_NS`] at the
    /// most. Keys that are held already go when they were to.
    pub fn hold_keys(&mut self, now_ns: u64) {
        self.hold_keys_until(now_ns, now_ns.saturating_add(HOLD_NS));
    }

    /// As [`Shell::hold_keys`], for as long as desktopd may take to show the
    /// window that a switch chose: what is typed is that window's.
    pub fn hold_keys_for_window(&mut self, now_ns: u64) {
        self.hold_keys_until(now_ns, now_ns.saturating_add(HANGS_NS + HOLD_NS));
    }

    fn hold_keys_until(&mut self, now_ns: u64, until_ns: u64) {
        let keys = &mut self.desktopd.surfaces.keys;
        if keys.hold.is_none() || (keys.are_due(now_ns) && keys.due().is_none()) {
            let until_ns = Some(until_ns);
            keys.hold = Some(Hold { until_ns, keys: Vec::new(), over: false });
        }
    }

    /// desktopd was asked for the panel of a switch between the windows: the
    /// keys are held for that alone, until it has the keyboard or the switch
    /// is over. Those that were held for another go first.
    pub fn hold_keys_for_switch(&mut self) {
        let keys = &mut self.desktopd.surfaces.keys;
        keys.hold = Some(Hold { until_ns: None, keys: Vec::new(), over: false });
        keys.switcher = None;
    }

    /// Whether the panel of the switch has the keyboard.
    pub fn switcher_has_keys(&self) -> bool {
        let keys = &self.desktopd.surfaces.keys;
        keys.switcher.is_some() && keys.has == keys.switcher
    }

    /// Whether the panel of the switch had the keyboard, and has it no more.
    pub fn switcher_lost_keys(&self) -> bool {
        self.desktopd.surfaces.keys.switcher.is_some() && !self.switcher_has_keys()
    }

    /// The switch is over: its panel has the keyboard no more, and does not
    /// have it if it comes yet.
    pub fn switcher_is_done(&mut self) {
        let has_keys = self.switcher_has_keys();
        let keys = &mut self.desktopd.surfaces.keys;
        keys.asked = None;
        if let Some(panel) = keys.switcher.take().filter(|_| has_keys) {
            self.keys_from(&panel);
        }
    }

    /// The keys that are held for a panel go now: what the key that had
    /// them held was for is done.
    pub fn held_keys_go(&mut self) {
        if let Some(hold) = &mut self.desktopd.surfaces.keys.hold {
            hold.over = true;
        }
    }

    /// Whether keys that were held need not wait for their time any more.
    pub fn held_keys_can_go(&self) -> bool {
        self.desktopd.surfaces.keys.hold.as_ref().is_some_and(|hold| hold.over)
    }

    /// Whether keys that were held are to go at `now_ns`.
    pub fn held_keys_are_due(&self, now_ns: u64) -> bool {
        self.desktopd.surfaces.keys.are_due(now_ns)
    }

    /// Holds `key`, or returns it if keys are not held.
    pub fn hold(&mut self, key: Key) -> Option<Key> {
        let keys = &mut self.desktopd.surfaces.keys;
        let Some(hold) = keys.hold.as_mut().filter(|hold| !hold.over) else { return Some(key) };
        let is_full = hold.keys.len() >= HELD_MOST;
        if !is_full {
            hold.keys.push(key);
        }
        // Those for a switch go to its panel alone, however many come.
        hold.over = hold.until_ns.is_some() && hold.keys.len() >= HELD_MOST;
        None
    }

    /// The keys that were held, which are held no more.
    pub fn take_held(&mut self) -> Vec<Key> {
        self.desktopd.surfaces.keys.hold.take().map_or_default(|hold| hold.keys)
    }

    /// Tells the program that has the keyboard that `modifiers` are down.
    pub fn tell_modifiers(&mut self, modifiers: ModifiersState) {
        let focus = self.seat.get_keyboard().and_then(|keyboard| keyboard.current_focus());
        if let Some(focus) = focus {
            let seat = self.seat.clone();
            let serial = SERIAL_COUNTER.next_serial();
            KeyboardTarget::modifiers(&focus, &seat, self, modifiers, serial);
        }
    }

    /// desktopd asks for the keyboard for the panel of `surface`, for the
    /// input of the person's that `serial` names.
    pub(super) fn take_keyboard(&mut self, surface: &WlSurface, serial: u32) {
        if self.desktopd.surfaces.of(surface).is_none() || !self.person_asked(serial, Use::Request)
        {
            return;
        }
        let now_ns = monotonic_ns();
        let until_ns = now_ns.saturating_add(COMES_WITHIN_NS);
        self.desktopd.surfaces.keys.asked = Some((surface.clone(), until_ns));
        self.hold_keys(now_ns);
        self.settle_panel_keys(surface);
    }

    /// The panel of `surface` was committed or asked for the keyboard: it
    /// has it now if it is to, and has it no more if it cannot.
    pub(super) fn settle_panel_keys(&mut self, surface: &WlSurface) {
        let Some(panel) = self.desktopd.surfaces.of(surface) else { return };
        let (mapped, takes) = (panel.mapped, panel.takes_keys());
        if !takes {
            if self.panel_with_keys() == Some(surface) {
                self.keys_from(surface);
            }
            // One that shows and cannot have it asked in vain.
            let asked = &mut self.desktopd.surfaces.keys.asked;
            asked.take_if(|(asked, _)| mapped && asked == surface);
            return;
        }
        let asked = &mut self.desktopd.surfaces.keys.asked;
        if let Some((_, until_ns)) = asked.take_if(|(asked, _)| asked == surface)
            && monotonic_ns() < until_ns
        {
            self.keys_to(surface);
            if self.drives.switch.is_for_panel() {
                let surfaces = &mut self.desktopd.surfaces;
                surfaces.keys.switcher = Some(surface.clone());
                if let Some(panel) = surfaces.of_mut(surface) {
                    panel.switches = true;
                }
            }
        }
    }

    /// Gives the keyboard to the panel of `surface`.
    fn keys_to(&mut self, surface: &WlSurface) {
        let keys = &mut self.desktopd.surfaces.keys;
        keys.asked = None;
        self.held_keys_go();
        if self.panel_with_keys() == Some(surface) {
            return;
        }
        self.end_popups_but(Some(surface));
        self.desktopd.surfaces.keys.has = Some(surface.clone());
        self.keyboard_with(Some(surface.clone()));
    }

    /// Gives the keyboard to the bar of a picture of the screen, once it shows
    /// and if it can have it: the person marks, and presses nothing for it.
    pub fn keys_to_shot_bar(&mut self) {
        let bar = self.desktopd.surfaces.shot_bar().filter(|bar| bar.takes_keys());
        if let Some(surface) = bar.map(|bar| bar.surface.clone()) {
            self.keys_to(&surface);
        }
    }

    /// The bar of a picture is done with the keyboard.
    pub fn keys_from_shot_bar(&mut self) {
        if let Some(surface) = self.shot_bar_with_keys() {
            self.keys_from(&surface);
        }
    }

    /// Gives the keyboard to the small picture of the one that was taken last,
    /// or back to the window if that has it. Returns whether the picture has it
    /// then, or none where no such picture shows.
    pub fn turn_keys_to_shot(&mut self) -> Option<bool> {
        let small = self.desktopd.surfaces.shot_taken().filter(|small| small.takes_keys());
        let surface = small?.surface.clone();
        if self.panel_with_keys() == Some(&surface) {
            self.keys_from(&surface);
            return Some(false);
        }
        self.keys_to(&surface);
        Some(true)
    }

    /// Whether the small picture has the keyboard.
    pub fn shot_has_keys(&self) -> bool {
        let small = self.desktopd.surfaces.shot_taken();
        small.is_some_and(|small| self.panel_with_keys() == Some(&small.surface))
    }

    /// The surface of the bar of a picture, if it has the keyboard.
    pub fn shot_bar_with_keys(&self) -> Option<WlSurface> {
        let bar = self.desktopd.surfaces.shot_bar()?;
        Some(bar.surface.clone()).filter(|surface| self.panel_with_keys() == Some(surface))
    }

    /// The panel of `surface` has the keyboard no more, if it has it: the
    /// window the person works in does.
    pub(super) fn keys_from(&mut self, surface: &WlSurface) {
        let keys = &mut self.desktopd.surfaces.keys;
        keys.asked.take_if(|(asked, _)| asked == surface);
        // Its popups are done with it, whoever has the keyboard.
        self.end_popups_of(surface);
        if self.desktopd.surfaces.keys.has.take_if(|has| has == surface).is_some() {
            let window = self.active().and_then(|window| window.wl_surface().map(Cow::into_owned));
            self.keyboard_with(window);
        }
    }

    /// The panel that has the keyboard gives it back to the window the
    /// person works in, which is to have a key.
    pub(in crate::shell_protocol) fn panel_gives_back_keys(&mut self) {
        if let Some(panel) = self.panel_with_keys().cloned() {
            self.keys_from(&panel);
        }
    }

    /// Gives the keyboard to `surface`.
    fn keyboard_with(&mut self, surface: Option<WlSurface>) {
        if let Some(keyboard) = self.seat.get_keyboard() {
            keyboard.set_focus(self, surface, SERIAL_COUNTER.next_serial());
        }
    }

    /// Who has the keyboard once the popups of `root` are done with it:
    /// `root`, unless that is a panel that does not have it.
    pub fn after_popups_of(&self, root: WlSurface) -> Option<WlSurface> {
        let surfaces = &self.desktopd.surfaces;
        if surfaces.of(&root).is_none() || surfaces.keys.has.as_ref() == Some(&root) {
            return Some(root);
        }
        let window = || self.active().and_then(|window| window.wl_surface().map(Cow::into_owned));
        surfaces.keys.has.clone().or_else(window)
    }

    /// The popups that had the keyboard, which are of `root`, are gone, and
    /// it goes to that if they had it until then: a panel that does not have
    /// it is not left with it.
    pub fn popups_ended(&mut self, root: WlSurface, had_keys: bool) {
        let focus = self.seat.get_keyboard().and_then(|keyboard| keyboard.current_focus());
        if root.alive() && (had_keys || focus.as_ref() == Some(&root)) {
            let to = self.after_popups_of(root);
            if to != focus {
                self.keyboard_with(to);
            }
        }
    }

    /// The person gave the keyboard to `window`, or to nothing: no panel
    /// has it or is to have it, and if it is a window's, the person is
    /// done with the panels that are told so.
    pub fn leave_panels(&mut self, window: bool) {
        let keys = &mut self.desktopd.surfaces.keys;
        (keys.has, keys.asked) = (None, None);
        if window {
            self.dismiss_but(None);
        }
    }

    /// A button went down on `under`: the person is done with every panel
    /// but the one it is on, and that one has the keyboard if it can.
    pub fn pressed_on_panel(&mut self, under: &Under) {
        let on = match under {
            Under::Panel { panel, .. } => Some(panel),
            _ => None,
        };
        self.dismiss_but(on);
        let Some(on) = on else { return };
        if self.desktopd.surfaces.of(on).is_some_and(super::Panel::takes_keys) {
            self.keys_to(on);
        }
    }

    /// Alt+F4 went down for whoever has the keyboard: if that is a panel
    /// itself, and not a popup of it, the person is done with it. Escape is
    /// the panel's own key, which may do something else before it closes.
    pub fn close_menu(&mut self) {
        let focus = self.seat.get_keyboard().and_then(|keyboard| keyboard.current_focus());
        let keys = &self.desktopd.surfaces.keys;
        if let Some(panel) = keys.has.clone().filter(|has| focus.as_ref() == Some(has)) {
            self.dismiss(|its| *its == panel);
        }
    }

    /// Tells every panel but `keep` that the person is done with it.
    fn dismiss_but(&mut self, keep: Option<&WlSurface>) {
        self.dismiss(|its| Some(its) != keep);
    }

    /// Tells the panels whose surface is one of `which` that the person
    /// is done with them: those that show, asked for it and were not told
    /// since they came.
    fn dismiss(&mut self, which: impl Fn(&WlSurface) -> bool) {
        let display = self.desktopd.display.clone();
        for panel in self.desktopd.surfaces.all_mut() {
            if panel.mapped && panel.now.dismiss && !panel.dismissed && which(&panel.surface) {
                panel.dismissed = true;
                send(&display, &panel.object, surface::DISMISSED, []);
            }
        }
    }
}
