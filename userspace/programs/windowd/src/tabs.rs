// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Windows as tabs of one frame: what the desktop does with them, for the
//! person and for their programs.
//!
//! Which windows share a frame, and how they stand in it, is
//! [`crate::windows::tabs`]; what programs say of theirs is
//! [`crate::tabs_protocol`]. Here a turn has the keyboard go along, a window
//! that opens finds its frame, and what programs asked for is done, once
//! with each settle of the desktop ([`Shell::ask_tabs`]).

use smithay::desktop::Window;
use smithay::utils::{Logical, Point};
use smithay::wayland::seat::WaylandFocus;
use smithay::wayland::shell::xdg::ToplevelSurface;
use window_frame::Bar;

use crate::manager;
use crate::places::Place;
use crate::shell::Shell;
use crate::tabs_protocol::{self, Ask};
use crate::titlebar::TitleBar;
use crate::windows::{Framed, Known};

impl Shell {
    /// Whether the title bar of `window` is windowd's whole because its frame
    /// has a bar of tabs there, or will as the window shows.
    pub fn has_tab_bar(&self, window: &Window) -> bool {
        tabs_protocol::always(window)
            || self.windows.tabs_of(window).len() > 1
            || (self.windows.framed(window).is_none()
                && self.windows.opens_beside(window).is_some())
    }

    /// Asks the program of `toplevel`, the window `window`, which was at
    /// `place` when it last showed, for its first drawing as a tab, if it
    /// opens as one. Returns a place on the screen it will show on.
    pub fn ask_as_tab(
        &self,
        window: &Window,
        toplevel: &ToplevelSurface,
        place: Option<&Place>,
        bar: Bar,
    ) -> Option<Point<f64, Logical>> {
        let beside = self.windows.opens_beside_as(window, place)?;
        self.windows.ask_as_tab(toplevel, &beside, bar)
    }

    /// `window` has just shown: it is a tab of the frame that its program, or
    /// where it was before, has it open in. Returns whether it is to come to
    /// the front there, for one that was put back behind another.
    pub fn show_as_tab(&mut self, window: &Window, known: Option<Known<'_>>) -> Option<bool> {
        let was = known.and_then(|known| known.place.tab);
        let named = self.windows.opens_beside_named(window);
        if let Some(was) = was.filter(|_| named.is_none())
            && self.windows.tab_back(window, was)
        {
            self.keep_as_frame(window);
            return Some(was.front);
        }
        let of = self.windows.opens_beside_as(window, known.map(|known| known.place))?;
        tabs_protocol::is_beside(window);
        self.tab_in(window, &of, None);
        Some(true)
    }

    /// Puts `window` into the frame of `of`, at `place` among its tabs or
    /// after `of`, if it may go there.
    pub fn tab_in(&mut self, window: &Window, of: &Window, place: Option<usize>) {
        if self.windows.tab_in(window, of, place) {
            self.keep_as_frame(window);
        }
    }

    /// `window` is kept on top if the frame it came into is.
    fn keep_as_frame(&mut self, window: &Window) {
        let other = self.windows.tabs_of(window).iter().find(|tab| *tab != window);
        let above = other.is_some_and(|other| TitleBar::of(other).above());
        TitleBar::of(window).keep_above(&self.display, above);
        self.windows.restack();
        self.changed.windows = true;
    }

    /// Has the frame of `window` show it. The keyboard stays where it is.
    pub fn turn_to_tab(&mut self, window: &Window) {
        let old = self.windows.front_tab(window).clone();
        if self.windows.turn_to(window) {
            self.close_popups(&[old]);
            self.changed.windows = true;
        }
    }

    /// Whether the person works in the frame `window` is in, or in a dialog
    /// of a window there.
    fn works_in_frame(&self, window: &Window) -> bool {
        self.active().is_some_and(|active| {
            let root = self.windows.root(active);
            self.windows.tabs_of(window).contains(&root)
        })
    }

    /// Turns the frame of `window` by so many tabs, with the keyboard if the
    /// person works in it.
    pub fn turn_tabs(&mut self, window: &Window, by: i32) {
        let front = self.windows.front_tab(window).clone();
        let Some(to) = self.windows.tab_beside(&front, by) else { return };
        if self.works_in_frame(window) {
            self.work_in(Some(&to));
        } else {
            self.turn_to_tab(&to);
        }
        self.changed.windows = true;
    }

    /// Gives `window` a frame of its own, with its corner at `at` or beside
    /// the one it leaves. If the person works in it, they go on doing so.
    pub fn move_tab_out(&mut self, window: &Window, at: Option<Point<i32, Logical>>) {
        let works = self.active() == Some(&self.windows.keys_for(window));
        if self.windows.take_out(window, at) {
            if works {
                self.work_in(Some(window));
            } else {
                // No program has a window come up over the person's.
                self.keep_in_front();
            }
        }
    }

    /// Gathers every window that goes with `window` into its frame, after the
    /// tabs that are there, in the order they opened. A minimized frame shows
    /// again if one of them does.
    pub fn merge_tabs(&mut self, window: &Window) {
        let opened: Vec<Window> =
            self.windows.opened().iter().map(|framed| framed.window.clone()).collect();
        let goes = |other: &&Window| self.windows.go_together(window, other);
        let others: Vec<Window> = opened.iter().filter(goes).cloned().collect();
        let minimized = self.windows.framed(window).is_some_and(Framed::minimized);
        if minimized && others.iter().any(|other| self.windows.frame_shows(other)) {
            self.windows.unminimize(window);
            self.keep_in_front();
        }
        for other in &others {
            self.tab_in(other, window, Some(usize::MAX));
        }
        let front = self.windows.front_tab(window).clone();
        if self.active().is_some_and(|active| !self.windows.showing(active)) {
            self.work_in(Some(&front));
        }
    }

    /// Asks the programs of all windows of the frame `window` is in to close
    /// them, those behind first: the one the person sees asks them last, and
    /// so in front. One that lies in a place of another's shows there no
    /// more, and its program is not asked: what runs in it goes on.
    pub fn close_frame(&mut self, window: &Window) {
        if let Some(of) = self.windows.close_pane(window) {
            self.focus(Some(&of));
            return self.went_to(&of);
        }
        let front = self.windows.front_tab(window).clone();
        let behind = self.windows.tabs_of(window).iter().filter(|tab| **tab != front);
        let all: Vec<Window> = behind.cloned().chain([front.clone()]).collect();
        for window in &all {
            manager::close(self, window);
        }
    }

    /// Asks the programs of the other windows of the frame `window` is in to
    /// close them.
    pub fn close_other_tabs(&mut self, window: &Window) {
        let others = self.windows.tabs_of(window).iter().filter(|tab| *tab != window);
        let others: Vec<Window> = others.cloned().collect();
        for other in &others {
            manager::close(self, other);
        }
    }

    /// The window that shows in the frame of `window` once that is gone, if
    /// it is the one that does and shares it.
    pub fn next_tab(&self, window: &Window) -> Option<Window> {
        let tabs = self.windows.tabs_of(window);
        let at = tabs.iter().position(|tab| tab == window)?;
        if self.windows.front_tab(window) != window {
            return None;
        }
        tabs.get(at + 1).or_else(|| tabs.get(at.checked_sub(1)?)).cloned()
    }

    /// Does what the programs asked of their tabs since the last settle, and
    /// has the windows part that go together no more.
    pub fn ask_tabs(&mut self) {
        if !self.changed.windows {
            return;
        }
        if self.windows.part_strangers() {
            self.keep_in_front();
        }
        let hear = self.windows.opened().iter().map(|framed| &framed.window);
        let hear: Vec<Window> =
            hear.filter(|window| tabs_protocol::hears(window)).cloned().collect();
        for window in &hear {
            if self.windows.named_beside(window).is_some() {
                let of = self.windows.opens_beside_named(window);
                tabs_protocol::is_beside(window);
                if let Some(of) = of {
                    self.join_shown(window, &of);
                }
            }
            let ask = tabs_protocol::take_ask(window);
            // While the person works in a place of a window of its, a program
            // has no other tab show there, as it does not put that window away.
            let stays = window.wl_surface().is_some_and(|its| self.works_in_pane_of(&its));
            match ask.filter(|ask| !stays || *ask == Ask::MoveOut) {
                Some(Ask::Turn(by)) => self.turn_tabs(window, by),
                Some(Ask::MoveOut) => self.move_tab_out(window, None),
                Some(Ask::MergeAll) => self.merge_tabs(window),
                None => {}
            }
        }
    }

    /// `window`, which shows already, is a tab beside `of` from now on, and
    /// the one that shows if the person works in it.
    fn join_shown(&mut self, window: &Window, of: &Window) {
        let works = self.active() == Some(&self.windows.keys_for(window));
        self.tab_in(window, of, None);
        if works {
            self.work_in(Some(window));
        }
    }

    /// Settles the frames' tabs, whose title bar each window has for them,
    /// and what each program is told.
    pub fn settle_tabs(&mut self) {
        self.windows.settle_tabs();
        for (window, now) in self.windows.told_of_tabs() {
            self.settle_bar(&window);
            tabs_protocol::tell(&self.display, &window, now);
        }
    }
}
