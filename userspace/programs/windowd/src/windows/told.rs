// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the desktop's shell asks of the windows and has done with them
//! ([`crate::shell_protocol::windows`]): where each is, the desktop it is
//! moved to, a window that is on all desktops of its screen, and the desk
//! that is cleared and put back.

use std::cell::Cell;

use smithay::desktop::Window;

use super::desks::Desk;
use super::{Framed, Windows, most_of};

/// Whether a window is on all desktops of its screen, kept with the
/// window.
#[derive(Debug, Default)]
struct Everywhere(Cell<bool>);

impl Framed {
    /// The name of the screen the window is on.
    pub fn screen(&self) -> &str {
        &self.screen
    }

    /// Which of that screen's desktops it is on.
    pub fn desk(&self) -> usize {
        self.desk
    }

    /// When it last had the keyboard: the larger, the later, and 0 for
    /// never.
    pub fn last_used(&self) -> u64 {
        self.used
    }

    /// The window it is a dialog of.
    pub fn dialog_of(&self) -> Option<&Window> {
        self.parent.as_ref()
    }

    /// Whether its size is not to be changed: its program takes one size
    /// alone.
    pub fn fixed(&self) -> bool {
        let (least, most) = self.limits();
        least == most && least.w > 0 && least.h > 0
    }

    /// Whether it is on all desktops of its screen.
    pub fn everywhere(&self) -> bool {
        everywhere(&self.window)
    }
}

/// Whether the person has `window` on all desktops of its screen.
fn everywhere(window: &Window) -> bool {
    window.user_data().get::<Everywhere>().is_some_and(|on| on.0.get())
}

impl Windows {
    /// Every window a program has drawn, in the order they opened.
    pub fn opened(&self) -> &[Framed] {
        &self.framed
    }

    /// How often a window was given the keyboard or brought forward.
    pub fn uses(&self) -> u64 {
        self.uses
    }

    /// Has `window`, or the window it is fastened to, be on all desktops of
    /// its screen with its dialogs, or on the one that shows alone.
    pub fn show_everywhere(&mut self, window: &Window, on: bool) {
        let holder = self.holder(window);
        if everywhere(&holder) == on {
            return;
        }
        holder.user_data().get_or_insert(Everywhere::default).0.set(on);
        for window in self.family_of(&holder) {
            if let Some(index) = self.framed.iter().position(|framed| framed.window == window) {
                self.framed[index].desk = self.row(&self.framed[index].screen).shown();
                self.put(index);
            }
        }
    }

    /// Has `window`, which has not shown yet, be on all desktops from the
    /// first.
    pub fn begins_everywhere(window: &Window) {
        window.user_data().get_or_insert(Everywhere::default).0.set(true);
    }

    /// The windows on the screen named `screen` that are on all of its
    /// desktops, and their dialogs: they are on whichever comes to show.
    pub(super) fn everywhere_on(&self, screen: &str) -> Vec<Window> {
        let on = |framed: &&Framed| {
            framed.screen == screen && self.with_parents(&framed.window).any(everywhere)
        };
        self.framed.iter().filter(on).map(|framed| framed.window.clone()).collect()
    }

    /// Has the desktop at `desk` of the screen named `screen` show, if the
    /// screen has it.
    pub fn show_desk(&mut self, screen: &str, desk: usize) {
        self.desk(screen, Desk::Show(desk), None);
    }

    /// Moves `window`, with the windows fastened to it and their dialogs,
    /// to the desktop at `desk` of the screen named `screen`: as far across
    /// and down that screen as it was on its own. Nothing moves to a
    /// desktop that is not there.
    pub fn move_to_desk(&mut self, window: &Window, screen: &str, desk: usize) {
        let screens = self.screens();
        let Some((_, to)) = screens.iter().find(|(name, _)| name == screen) else { return };
        if desk >= self.row(screen).count() {
            return;
        }
        for window in self.family_of(&self.holder(window)) {
            let Some(index) = self.framed.iter().position(|framed| framed.window == window) else {
                continue;
            };
            let from = most_of(&screens, Windows::on(&self.framed[index])).map(|(_, area)| *area);
            if let Some(from) = from {
                self.framed[index].home = None;
                self.carry(index, from, *to);
            }
            let framed = &mut self.framed[index];
            (framed.screen, framed.desk) = (screen.to_owned(), desk);
            // A snapped window fills its zone as that desktop has it.
            if let Some(zone) = framed.zone.filter(|_| !framed.full) {
                self.snap_on(index, &(screen.to_owned(), *to), zone);
            }
            self.put(index);
        }
    }

    /// Minimizes every window that shows. Returns them, from the back to
    /// the front.
    pub fn clear(&mut self) -> Vec<Window> {
        let showing: Vec<Window> = self.space.elements().cloned().collect();
        for window in &showing {
            if let Some(framed) = self.framed_mut(window) {
                framed.minimized = true;
            }
            self.space.unmap_elem(window);
        }
        showing
    }

    /// The windows that show on the screen `window` is on, but it, the
    /// windows it is a dialog of and the dialogs of them all, from the back
    /// to the front.
    pub fn beside(&self, window: &Window) -> Vec<Window> {
        let family = self.family_of(&self.root(window));
        let Some(screen) = self.framed(window).map(Framed::screen) else { return Vec::new() };
        let on = |other: &&Window| {
            !family.contains(other)
                && self.framed(other).is_some_and(|framed| framed.screen() == screen)
        };
        self.space.elements().filter(on).cloned().collect()
    }

    /// Shows `windows` again where they were, over one another as they are
    /// listed, from the back to the front.
    pub fn put_back(&mut self, windows: &[Window]) {
        for window in windows {
            let Some(index) = self.framed.iter().position(|framed| framed.window == *window) else {
                continue;
            };
            if core::mem::take(&mut self.framed[index].minimized) {
                self.put(index);
            }
            if self.space.element_location(window).is_some() {
                self.space.raise_element(window, false);
            }
        }
        self.restack();
    }
}
