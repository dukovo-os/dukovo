// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The windows that a switch goes through while desktopd shows no panel for
//! it, and what shows one of them.
//!
//! A switch that is let go of quickly is windowd's to do
//! ([`crate::drives::switching`]), and one that is held longer is
//! desktopd's: the same keys must come to the same window. So the windows
//! are taken from what desktopd is told of them, in the order its panel lists
//! them (desktopd's `views.rs` and `switcher.rs`). Which of them there are is
//! the person's to say, for both (desktop.json(5), `switcher`). windowd's own
//! list, which Alt+Tab shows where there is no desktopd, has the same ones.

use core::cmp::Reverse;

use settings_file::desktop::Reach;
use smithay::desktop::Window;
use smithay::output::Output;
use window_protocols::shell::state;

use super::{Now, listed, number};
use crate::shell::Shell;

/// Whether the person works in the window of `now`.
fn works_in(now: &Now<'_>) -> bool {
    now.state & state::ACTIVE != 0 && !now.framed.minimized()
}

/// Where a window comes in a switch, which is beside its place in the order
/// they opened: the last used come first, and the minimized ones after all
/// others in the same order. Of two that nobody used it is the later one.
fn rank((at, now): &(usize, Now<'_>)) -> (bool, Reverse<u32>, Reverse<usize>) {
    (now.framed.minimized(), Reverse(number(now.used, u32::MAX)), Reverse(*at))
}

/// The windows `there` in the order a switch goes through them, and the place
/// of the one the person works in.
fn in_order(mut there: Vec<(usize, Now<'_>)>) -> (Vec<Window>, Option<usize>) {
    there.sort_by_key(rank);
    let present = there.iter().position(|(_, now)| works_in(now));
    (there.into_iter().map(|(_, now)| now.framed.window.clone()).collect(), present)
}

impl Shell {
    /// The windows that a switch goes through, in the order they opened: those
    /// of the desktops that show, or of every desktop, on the screen the
    /// person is on, or on every one, with the minimized ones or without, as
    /// they have it. A window that is on all desktops is on each, and of the
    /// tabs of a frame the one that shows stands for all.
    fn switchable(&self) -> impl Iterator<Item = Now<'_>> {
        let on = self.present_screen().map(Output::name);
        let (of, desks) = (self.switcher, self.windows.desks());
        listed(self).into_iter().filter(move |now| {
            let framed = now.framed;
            let shown = || desks.row(framed.screen()).shown() == framed.desk();
            (of.desktops == Reach::All || framed.everywhere() || shown())
                && (of.screens == Reach::All || on.as_deref() == Some(framed.screen()))
                && (of.minimized || !framed.minimized())
                && !framed.behind()
        })
    }

    /// The windows of a switch where there is no desktopd, and the place of
    /// the one the person works in, if that is one of them.
    pub fn switched_alone(&self) -> (Vec<Window>, Option<usize>) {
        in_order(self.switchable().enumerate().collect())
    }

    /// The windows of a switch that desktopd shows, or could: it was told of
    /// each. With `only_app` those of the app of the window the person works
    /// in, or of the first. Beside them the place of the window the person
    /// works in, if that is one of them.
    pub fn switched(&self, only_app: bool) -> (Vec<Window>, Option<usize>) {
        let told = &self.desktopd.windows.windows;
        // Each with its place in the order desktopd was told of them.
        let there = self.switchable().filter_map(|now| {
            let at = told.iter().position(|shown| shown.window == now.framed.window)?;
            told[at].place.is_some().then_some((at, now))
        });
        let mut there: Vec<(usize, Now<'_>)> = there.collect();
        if only_app {
            let first = there.iter().min_by_key(|there| rank(there));
            let present = there.iter().find(|(_, now)| works_in(now)).or(first);
            let app = present.map(|(at, _)| told[*at].belongs.clone());
            there.retain(|(at, _)| Some(&told[*at].belongs) == app.as_ref());
        }
        in_order(there)
    }

    /// Shows `window` on its own desktop, out of the minimized ones and
    /// over the others, with the keyboard, as a choice from the list of
    /// windows does. A window with a modal dialog has that take the
    /// keyboard, and one with another program's in a place of it the one of
    /// the two that the person worked in last.
    pub fn go_to(&mut self, window: &Window) {
        let window = &self.windows.comes_back_to(window);
        let Some(framed) = self.windows.framed(window) else { return };
        let (screen, desk) = (framed.screen().to_owned(), framed.desk());
        // A switch between the windows has come to this one.
        self.drives.switch.over();
        self.desktopd.keys.take_shows();
        self.went_elsewhere = true;
        self.show_desk(&screen, desk);
        self.focus(Some(window));
        self.went_to(window);
        // What was typed after the key that led here is the window's.
        self.held_keys_go();
    }
}
