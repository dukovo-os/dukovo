// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The windows that a switch goes through while desktopd shows no panel for
//! it, and what shows one of them.
//!
//! A switch that is let go of quickly is windowd's to do
//! ([`crate::drives::switching`]), and one that is held longer is
//! desktopd's: the same keys must come to the same window. So the windows
//! are taken from what desktopd is told of them, in the order its panel lists
//! them (desktopd's `views.rs` and `switcher.rs`).

use smithay::desktop::Window;
use window_protocols::shell::state;

use super::{Now, listed, number};
use crate::shell::Shell;

impl Shell {
    /// The windows of the desktops that show, on every screen: the last used
    /// first, and the minimized ones after all others in the same order. With
    /// `only_app` those of the app of the window the person works in, or of
    /// the first. Beside them the place of the window the person works in, if
    /// that is one of them.
    pub fn switched(&self, only_app: bool) -> (Vec<Window>, Option<usize>) {
        let told = &self.desktopd.windows.windows;
        let here = |now: &Now<'_>| {
            let shown = self.windows.desks().row(now.framed.screen()).shown();
            now.framed.everywhere() || now.framed.desk() == shown
        };
        // Each with its place in the order desktopd was told of them.
        let mut there: Vec<(usize, Now<'_>)> = listed(self)
            .into_iter()
            .filter(here)
            .filter_map(|now| {
                let at = told.iter().position(|shown| shown.window == now.framed.window)?;
                told[at].place.is_some().then_some((at, now))
            })
            .collect();
        there.sort_by_key(|(at, now)| {
            let last = |number| core::cmp::Reverse(number);
            (now.framed.minimized(), last(number(now.used, u32::MAX)), core::cmp::Reverse(*at))
        });
        let works_in =
            |(_, now): &(usize, Now<'_>)| now.state & state::ACTIVE != 0 && !now.framed.minimized();
        if only_app {
            let present = there.iter().find(|there| works_in(there)).or(there.first());
            let app = present.map(|(at, _)| told[*at].belongs.clone());
            there.retain(|(at, _)| Some(&told[*at].belongs) == app.as_ref());
        }
        let present = there.iter().position(works_in);
        (there.into_iter().map(|(_, now)| now.framed.window.clone()).collect(), present)
    }

    /// Shows `window` on its own desktop, out of the minimized ones and
    /// over the others, with the keyboard, as a choice from the list of
    /// windows does. A window with a modal dialog has that take the
    /// keyboard.
    pub fn go_to(&mut self, window: &Window) {
        let Some(framed) = self.windows.framed(window) else { return };
        let (screen, desk) = (framed.screen().to_owned(), framed.desk());
        // A switch between the windows has come to this one.
        self.drives.switch.over();
        self.desktopd.keys.take_shows();
        self.windows.show_desk(&screen, desk);
        self.focus(Some(window));
        // What was typed after the key that led here is the window's.
        self.held_keys_go();
    }
}
