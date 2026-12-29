// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The bar of a picture of the screen, which desktopd draws while windowd
//! has the marking (ADR 1317).
//!
//! The bar is a panel like any other, but that it shows over the still
//! screens and is the one surface that hears the person while they mark: the
//! pointer where the bar and its menus are, and the keys that are not the
//! marking's own ([`is_marking_key`]). What they press on it comes back as
//! [`Wish`]es, each with the serial of that press.
//!
//! Where desktopd has not shown its bar after [`HANGS_NS`], or ends or hangs
//! before, windowd draws the bar it has itself. When the bar is windowd's
//! plain one on a desktop where desktopd runs, look there.

use input::abi::{KEY_C, KEY_DOWN, KEY_ENTER, KEY_ESC, KEY_KPENTER, KEY_LEFT, KEY_RIGHT, KEY_UP};
use smithay::backend::renderer::Bind;
use smithay::backend::renderer::pixman::PixmanRenderer;
use smithay::input::pointer::MotionEvent;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, SERIAL_COUNTER};
use sysapi::time::monotonic_ns;
use window_protocols::shell::Shot;
use window_protocols::shell::held::ShotChoice;

use super::{Desktop, ms};
use crate::link::Link;
use crate::screen_picture::marking::{Does, Way};
use crate::screen_picture::{BarComes, Stage};
use crate::shell_protocol::HANGS_NS;
use crate::shell_protocol::shots::Wish;

/// Whether the key of Linux code `code` is the marking's while desktopd's bar
/// has the keyboard: those that mark, take and leave.
pub(super) fn is_marking_key(code: u16) -> bool {
    [KEY_LEFT, KEY_RIGHT, KEY_UP, KEY_DOWN, KEY_ENTER, KEY_KPENTER, KEY_ESC, KEY_C].contains(&code)
}

/// How the marking calls what a picture is of.
fn way_of(shot: Shot) -> Way {
    match shot {
        Shot::Part => Way::Part,
        Shot::Window => Way::Window,
        Shot::Screen => Way::Screen,
    }
}

impl<L: Link> Desktop<L>
where
    PixmanRenderer: Bind<L::Pixels>,
{
    /// Whether the person marks a picture for themselves, whose bar desktopd
    /// draws.
    fn has_shot_bar(&self) -> bool {
        self.picturing.marking().is_some_and(|marking| !marking.has_own_bar())
    }

    /// A marking of the person's begins at `now_ns`: desktopd is to show the
    /// bar for it, if it runs.
    pub(super) fn begin_shot_bar(&mut self, now_ns: u64) {
        if !self.shell.desktopd.draws_shot_bar(now_ns) {
            return;
        }
        self.picturing.bar = BarComes::Asked;
        if !self.picturing.as_last {
            self.picturing.choices.of = Shot::Part;
        }
        let way = way_of(self.picturing.choices.of);
        if let Some(Stage::Marking(shown)) = &mut self.picturing.stage {
            shown.marking.bar_is_elsewhere(true);
            shown.marking.choose(way);
            shown.settle(self.shell.windows.dress());
        }
    }

    /// Does what the person pressed on the bar, tells desktopd what the bar
    /// shows, and gives it the keyboard.
    pub(super) fn settle_shot_bar(&mut self) {
        let wishes = self.shell.desktopd.take_shot_wishes();
        if !wishes.is_empty() {
            // Each is the person's, whose press it had, though a program that
            // drives the desktop may be what it settles for just then.
            let driven = std::mem::take(&mut self.shell.clipboard.inputs.driven);
            wishes.into_iter().for_each(|wish| self.do_wish(wish));
            self.shell.clipboard.inputs.driven = driven;
        }
        let marking = self.picturing.marking().filter(|marking| !marking.has_own_bar());
        let area = marking.map(|marking| marking.screens()[marking.on()].area);
        let Some(area) = area else {
            self.shell.desktopd.tell_shot_bar(None);
            self.shell.keys_from_shot_bar();
            return;
        };
        let screen = self.shell.windows.output_of(area).cloned();
        let bar = screen.as_ref().map(|screen| (screen, self.picturing.choices));
        self.shell.desktopd.tell_shot_bar(bar);
        if self.shell.desktopd.surfaces.shot_bar().is_some() {
            self.picturing.bar = BarComes::Here;
            self.shell.keys_to_shot_bar();
        }
    }

    /// Does `wish` of the person's, if they mark still.
    fn do_wish(&mut self, wish: Wish) {
        // The bar may have gone since they pressed it.
        if !self.has_shot_bar() && !matches!(wish, Wish::Save(_)) {
            return;
        }
        let now_ns = monotonic_ns();
        match wish {
            Wish::Take => self.marks_on(now_ns, |marking| marking.taken(), false),
            Wish::Leave => self.marks_on(now_ns, |_| Does::Leaves, false),
            Wish::Save(number) => self.save_shot(number),
            Wish::Choose(choice) => {
                let chooses_way = matches!(choice, ShotChoice::Of(_));
                let choices = &mut self.picturing.choices;
                match choice {
                    ShotChoice::Of(of) => choices.of = of,
                    ShotChoice::Delay(seconds) => choices.delay = seconds,
                    ShotChoice::Pointer(on) => choices.pointer = on,
                    ShotChoice::Shadow(on) => choices.shadow = on,
                }
                let (way, pointer) = (way_of(choices.of), choices.pointer);
                if let Some(Stage::Marking(shown)) = &mut self.picturing.stage {
                    shown.with_pointer = pointer;
                }
                self.marks_on(now_ns, |marking| marking.choose(way), false);
                if let Some(marking) = self.picturing.marking().filter(|_| chooses_way) {
                    self.shell.reader.did(&marking.says_way());
                }
            }
        }
    }

    /// Has windowd draw the bar itself at `now_ns`, if desktopd ended, hangs
    /// or did not show its own in time.
    pub(super) fn shot_bar_step(&mut self, now_ns: u64) {
        if !self.has_shot_bar() {
            self.picturing.bar = BarComes::Here;
            return;
        }
        let late = match self.picturing.bar {
            BarComes::Asked => {
                self.shell.desktopd.ask_alive(now_ns);
                self.picturing.bar = BarComes::Until(now_ns.saturating_add(HANGS_NS));
                false
            }
            BarComes::Until(until) => until <= now_ns,
            BarComes::Here => false,
        };
        if late || !self.shell.desktopd.draws_shot_bar(now_ns) {
            self.picturing.bar = BarComes::Here;
            if let Some(Stage::Marking(shown)) = &mut self.picturing.stage {
                shown.marking.bar_is_elsewhere(false);
                shown.settle(self.shell.windows.dress());
            }
            self.shell.changed.windows = true;
            self.settle();
        }
    }

    /// What of the bar and its menus hears the pointer at `at`, and where
    /// that surface's corner is. Nothing does while a button is held for the
    /// marking, and nothing hears a program that drives the desktop.
    fn bar_under(&self, at: Point<f64, Logical>) -> Option<(WlSurface, Point<f64, Logical>)> {
        let marking = self.picturing.marking().filter(|marking| !marking.has_own_bar())?;
        if marking.is_pressed() || self.shell.clipboard.inputs.driven {
            return None;
        }
        self.shell.desktopd.surfaces.shot_bar()?.under(at)
    }

    /// Whether the pointer is on the bar or a menu of it.
    pub(super) fn is_on_bar(&self) -> bool {
        self.bar_under(self.shell.pointer_at()).is_some()
    }

    /// The pointer went to `at` while the person marks. Returns whether the
    /// bar has it: the marking hears nothing then.
    pub(super) fn bar_moves(&mut self, time_ns: u64, at: Point<f64, Logical>) -> bool {
        let Some(pointer) = self.shell.seat.get_pointer() else { return false };
        let focus = self.bar_under(at);
        let on_bar = focus.is_some() || !self.picturing.on_bar.is_empty();
        // It hears that the pointer left it, too.
        let was_on = || {
            let bar = self.shell.desktopd.surfaces.shot_bar();
            let had = pointer.current_focus();
            had.zip(bar).is_some_and(|(had, bar)| bar.has(&had))
        };
        if on_bar || was_on() {
            let serial = SERIAL_COUNTER.next_serial();
            let moved = MotionEvent { location: at, serial, time: ms(time_ns) };
            let comes = focus.as_ref().map(|(surface, _)| surface);
            self.shell.stamps.pointer([pointer.current_focus().as_ref(), comes], time_ns);
            pointer.motion(&mut self.shell, focus, &moved);
            pointer.frame(&mut self.shell);
        }
        pointer.set_location(at);
        on_bar
    }

    /// The button `code` went down or up at `at` while the person marks.
    /// Returns whether that is the bar's. A press beside a menu of the bar
    /// closes the menu, and marks nothing.
    pub(super) fn bar_button(
        &mut self,
        time_ns: u64,
        at: Point<f64, Logical>,
        code: u16,
        pressed: bool,
    ) -> bool {
        if !pressed {
            let was = self.picturing.on_bar.iter().position(|other| *other == code);
            let Some(was) = was else { return false };
            self.picturing.on_bar.swap_remove(was);
        } else if self.bar_under(at).is_some() {
            self.picturing.on_bar.push(code);
        } else if self.has_shot_bar() && self.shell.has_popups() {
            if !self.shell.clipboard.inputs.driven {
                self.shell.end_popups(None);
            }
            self.on_banner.push(code);
            return true;
        } else {
            return false;
        }
        self.give_button(time_ns, at, (code, pressed), None);
        self.shell.changed.windows = true;
        self.settle();
        true
    }
}
