// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The windows that share a frame as tabs.
//!
//! A frame with several windows is the frame of the one in front, and every
//! part of windowd that takes a window for a frame takes that one. The others
//! are behind it: they do not show, wherever the frame is, and neither do
//! their dialogs. [`Windows::settle_tabs`] has each stand where the one in
//! front does and asks its program for the same size, so that a turn to it
//! shows it at once as it is to be.
//!
//! Which windows go together is not for a program to say alone: only those
//! of one connection and one app do, and a private one never with one that
//! is not ([`crate::tabs_protocol`]). A window that ceases to go with the
//! others leaves their frame when the tabs are next settled.
//!
//! Where a tab shows what it should not, look at `mark_behind`; where one
//! shows at the place or the size of another, at `follow`.

pub mod sets;

use smithay::desktop::Window;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::State;
use smithay::utils::{Logical, Point, Size};
use smithay::wayland::shell::xdg::ToplevelSurface;
use window_frame::tabs::{Row, Shown, Tab, TabPart};
use window_frame::{Margins, Shape, Theme};

use super::resize::answered;
use super::shape::Lead;
use super::zones::Fills;
use super::{Back, Framed, Restore, STEP, Windows, elevated, inside, tiled};
use crate::places::Place;
use crate::tabs_protocol::{self, Key};
use crate::titlebar::TitleBar;
use sets::Saved;

/// What the person does with a bar of tabs, which it shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Touch {
    /// What the pointer is on.
    pub lit: Option<TabPart>,
    /// What is held down.
    pub pressed: Option<TabPart>,
    /// The place where the tab in the person's hand would go.
    pub place: Option<usize>,
    /// Which tab is in their hand.
    pub in_hand: Option<usize>,
}

/// The bar of tabs that a frame shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bar {
    row: Row,
    /// Each tab's title, and whether it has changes not saved.
    tabs: Vec<(String, bool)>,
    touch: Touch,
}

impl Bar {
    /// Which tabs it has.
    pub fn row(&self) -> Row {
        self.row
    }

    /// Each tab's title, and whether it has changes not saved.
    pub fn tabs(&self) -> &[(String, bool)] {
        &self.tabs
    }

    /// Its tabs as the frame library takes them.
    pub fn drawn(&self) -> Vec<Tab<'_>> {
        self.tabs.iter().map(|(title, edited)| Tab { title, edited: *edited }).collect()
    }

    /// The bar with `tabs`, its own as [`Bar::drawn`] has them, as the frame
    /// library takes it.
    pub fn shown<'a>(&self, tabs: &'a [Tab<'a>]) -> Shown<'a> {
        let Touch { lit, pressed, place, in_hand } = self.touch;
        Shown { tabs, lit, pressed, place, in_hand }
    }
}

impl Framed {
    /// Whether the window has changes not saved.
    pub fn edited(&self) -> bool {
        TitleBar::of(&self.window).hints().edited
    }

    /// The bar of tabs its frame shows, if it has one.
    pub fn tab_bar(&self) -> Option<&Bar> {
        self.tabs.as_ref()
    }

    /// Whether another tab of its frame, or of that of the window it is a
    /// dialog of, shows in its place.
    pub fn behind(&self) -> bool {
        self.behind
    }

    /// Whether it is behind and was asked for a size it has not drawn yet:
    /// it is told that it can be seen until it has, as a program draws
    /// nothing while it cannot.
    pub fn catches_up(&self) -> bool {
        self.behind && !self.minimized && self.catches_up.is_some()
    }

    /// Its program drew it: it may have the size it was asked for.
    pub(super) fn caught_up(&mut self, toplevel: &ToplevelSurface) {
        let drawn = answered(toplevel);
        self.catches_up = self
            .catches_up
            .filter(|asked| !drawn.is_some_and(|drawn| drawn.is_no_older_than(asked)));
    }

    /// The size of the frame's box while it fills nothing of the screen, as
    /// far as that is known.
    pub fn free_size(&self) -> Option<Size<i32, Logical>> {
        match self.layout.shape {
            Shape::Normal if self.zone.is_none() => Some(self.frame().size),
            _ => self.restore.frame.or(self.back.map(|back| back.frame)),
        }
    }

    /// Where the frame's corner is while it fills nothing of the screen.
    fn free_corner(&self) -> Option<Point<i32, Logical>> {
        match self.layout.shape {
            Shape::Normal if self.zone.is_none() => Some(self.at),
            _ => self.restore.at.or(self.back.map(|back| back.at)),
        }
    }

    /// Has the window stand as `front` does, the one in front of its frame:
    /// at its place, on its desktop, filling what it fills.
    fn stand_as(&mut self, front: &Framed) {
        (self.screen, self.desk) = (front.screen.clone(), front.desk);
        self.minimized = front.minimized;
        (self.fills, self.zone, self.full) = (front.fills, front.zone, front.full);
        (self.restore, self.back) = (front.restore, front.back);
        (self.home, self.came, self.aside) = (front.home.clone(), front.came, front.aside);
        self.resize = None;
        self.at = match self.layout.shape {
            Shape::Full if self.full => self.full_at(),
            Shape::Normal if front.layout.shape != Shape::Normal && self.zone.is_none() => {
                front.free_corner().unwrap_or(front.at)
            }
            _ if front.fills() != Fills::Nothing => self.filled_at(),
            _ => front.at,
        };
        // Its program has yet to draw it free of the screen, and it goes
        // then to where the frame is.
        if self.layout.shape != Shape::Normal && front.layout.shape == Shape::Normal {
            let (at, frame) = (front.at, front.frame().size);
            self.restore = Restore { at: Some(at), frame: Some(frame) };
            self.back = Some(Back { at, frame });
        }
    }

    /// Asks its program to draw the window as `front` is asked to be: of the
    /// same shape, and of the size the frame has.
    fn ask_as(&mut self, theme: &Theme, front: &Framed) {
        let (Some(its), Some(toplevel)) = (front.window.toplevel(), self.window.toplevel()) else {
            return;
        };
        let (maximized, full) = its.with_pending_state(|state| {
            (state.states.contains(State::Maximized), state.states.contains(State::Fullscreen))
        });
        let bar = TitleBar::of(&self.window).told();
        let size = match front.fills() {
            Fills::Screen => Some(front.fills.size),
            Fills::All => Some(self.size_in(theme, Shape::Maximized, bar, front.fills.size)),
            Fills::Zone(_) => Some(self.size_in(theme, Shape::Normal, bar, front.fills.size)),
            Fills::Nothing => front.free_size().map(|frame| {
                let within = Margins::of(theme, Shape::Normal, bar).within((frame.w, frame.h));
                self.fitted(theme, bar, within, Lead::Fit)
            }),
        };
        toplevel.with_pending_state(|state| {
            for (its, has) in [(State::Maximized, maximized), (State::Fullscreen, full)] {
                if has {
                    state.states.set(its);
                } else {
                    state.states.unset(its);
                }
            }
            state.states.unset(State::Resizing);
            tiled(&mut state.states, front.zone.filter(|_| !maximized));
            state.size = size.or(state.size);
        });
        if let Some(serial) = toplevel.send_pending_configure()
            && size.is_some_and(|size| size != self.window.geometry().size)
        {
            self.catches_up = Some(serial);
        }
    }
}

impl Windows {
    fn index(&self, window: &Window) -> Option<usize> {
        self.framed.iter().position(|framed| framed.window == *window)
    }

    /// The group `window` tabs in: none for a dialog, for one whose program
    /// has it be alone, and for an elevated one, whose frame says that it is
    /// where the tabs would be (ADR 0843).
    pub fn tab_key(&self, window: &Window) -> Option<Key> {
        if self.parent(window).is_some() || elevated(window) {
            return None;
        }
        tabs_protocol::key_of(window, self.private(window))
    }

    /// The windows of the frame `window` is in, in the order of their tabs.
    pub fn tabs_of<'a>(&'a self, window: &'a Window) -> &'a [Window] {
        self.tabs.tabs(window)
    }

    /// The window that shows of the frame `window` is in.
    pub fn front_tab<'a>(&'a self, window: &'a Window) -> &'a Window {
        self.tabs.front_of(window)
    }

    /// The window `by` tabs after `window` in its frame.
    pub fn tab_beside(&self, window: &Window, by: i32) -> Option<Window> {
        self.tabs.beside(window, by).cloned()
    }

    /// The tab `window` is, as it is kept with its place.
    pub(super) fn kept_tab(&self, window: &Window) -> Option<Saved> {
        self.tabs.kept(window)
    }

    /// The frames made from now on have numbers above `used`.
    pub fn number_tabs_after(&mut self, used: u32) {
        self.tabs.number_after(used);
    }

    /// Whether `window` and `other` may share a frame.
    pub fn go_together(&self, window: &Window, other: &Window) -> bool {
        let key = self.tab_key(window);
        window != other && key.is_some() && key == self.tab_key(other)
    }

    /// Whether `window` may be put into the frame of `of`: they go together
    /// and there is room.
    pub fn may_join(&self, window: &Window, of: &Window) -> bool {
        self.go_together(window, of) && self.tabs.has_room(of)
    }

    /// The window that `window`, which has not shown, opens beside as a tab:
    /// the one its program names, or the one last used that shows of those it
    /// goes with, if it is to open as a tab.
    pub fn opens_beside(&self, window: &Window) -> Option<Window> {
        if tabs_protocol::beside(window).is_some() {
            return self.opens_beside_named(window);
        }
        if !tabs_protocol::opens_as_tab(window) {
            return None;
        }
        let shows = |framed: &&Framed| {
            self.showing(&framed.window) && self.may_join(window, &framed.window)
        };
        self.by_use().into_iter().find(shows).map(|framed| framed.window.clone())
    }

    /// As [`Windows::opens_beside`], for a window that was at `place` when it
    /// last showed. One that was a tab in a run before this one waits for the
    /// others of its frame, wherever another frame of its group is.
    pub fn opens_beside_as(&self, window: &Window, place: Option<&Place>) -> Option<Window> {
        let was = place.and_then(|place| place.tab);
        let waits = was.is_some_and(|tab| self.tabs.is_of_before(tab));
        self.opens_beside(window).filter(|_| !waits || tabs_protocol::beside(window).is_some())
    }

    /// The window that the program of `window` names for it to be a tab
    /// beside, once that has shown.
    pub fn named_beside(&self, window: &Window) -> Option<&Window> {
        self.of_surface(&tabs_protocol::beside(window)?)
    }

    /// That window, if they go together and there is room.
    pub fn opens_beside_named(&self, window: &Window) -> Option<Window> {
        self.named_beside(window).filter(|sibling| self.may_join(window, sibling)).cloned()
    }

    /// Whether the frame that `window` is in shows, or for a dialog that of
    /// the window it is one of.
    pub fn frame_shows(&self, window: &Window) -> bool {
        self.showing(window) || {
            let root = self.root(window);
            self.framed(window).is_some_and(Framed::behind) && self.showing(self.front_tab(&root))
        }
    }

    /// Asks the program of `toplevel`, in the window's first configure, to
    /// draw the window as a tab of the frame `beside` is in. Returns a place
    /// on the screen it will show on.
    pub fn ask_as_tab(
        &self,
        toplevel: &ToplevelSurface,
        beside: &Window,
        bar: window_frame::Bar,
    ) -> Option<Point<f64, Logical>> {
        let theme = &self.dress.theme;
        let front = self.framed(self.front_tab(beside))?;
        let fills = front.fills();
        let size = match fills {
            Fills::Screen => Some(front.fills.size),
            Fills::All => Some(inside(theme, Shape::Maximized, bar, front.fills.size)),
            Fills::Zone(_) => Some(inside(theme, Shape::Normal, bar, front.fills.size)),
            Fills::Nothing => front.free_size().map(|size| inside(theme, Shape::Normal, bar, size)),
        };
        toplevel.with_pending_state(|state| {
            state.size = size;
            match fills {
                Fills::Screen => {
                    state.states.set(State::Fullscreen);
                }
                Fills::All => {
                    state.states.set(State::Maximized);
                }
                Fills::Zone(zone) => tiled(&mut state.states, Some(zone)),
                Fills::Nothing => {}
            }
        });
        let frame = front.frame();
        Some(frame.loc.to_f64() + frame.size.to_f64().downscale(2.0).to_point())
    }

    /// Puts `window` into the frame of `of`, at `place` among its tabs or
    /// after `of`, if the two go together and there is room. It shows once
    /// the frame is turned to it. Returns whether it is there.
    pub fn tab_in(&mut self, window: &Window, of: &Window, place: Option<usize>) -> bool {
        if self.tabs.tabs(of).contains(window) || !self.may_join(window, of) {
            return false;
        }
        self.leave_tabs(window);
        self.groups.forget(window);
        self.tabs.put(window.clone(), of, place);
        self.settle_tabs();
        true
    }

    /// `window`, which has just shown, came back as the tab `saved`: it is in
    /// the frame of those that were there with it. Returns whether
    /// there are any.
    pub fn tab_back(&mut self, window: &Window, saved: Saved) -> bool {
        let met = self.tabs.came_back(window, saved);
        let Some((of, place)) = met.filter(|(of, _)| self.go_together(window, of)) else {
            return false;
        };
        self.groups.shares_frame(window);
        self.tabs.put(window.clone(), &of, Some(place));
        self.settle_tabs();
        true
    }

    /// Moves `window` to `place` among the tabs of its frame. Returns
    /// whether it went.
    pub fn reorder_tab(&mut self, window: &Window, place: usize) -> bool {
        self.tabs.reorder(window, place) && {
            self.settle_tabs();
            true
        }
    }

    /// Has the bar of the frame of `window` show the tabs from `by` further
    /// on, as far as there are any.
    pub fn scroll_tabs(&mut self, window: &Window, by: i32) {
        let laid = self.framed(window).and_then(|framed| framed.layout.tabs);
        let Some(first) = laid.filter(|laid| !laid.shows_all()).map(|laid| laid.row().first) else {
            return;
        };
        // The bar keeps to the last with which every place is filled.
        self.tabs.scroll(window, first.saturating_add_signed(by as isize));
        self.settle_tabs();
    }

    /// Has that bar show the tabs before those it does, or after them for not
    /// `back`. One tab that showed shows still, for the person to find their
    /// place by.
    pub fn page_tabs(&mut self, window: &Window, back: bool) {
        let laid = self.framed(window).and_then(|framed| framed.layout.tabs);
        let Some(laid) = laid else { return };
        // A bar has at most as many tabs as the protocol allows.
        let shown = (0..laid.row().count).filter(|tab| laid.tab(*tab).is_some()).count() as i32;
        let by = (shown - 1).max(1);
        self.scroll_tabs(window, if back { -by } else { by });
    }

    /// Has the frame of `window` show it, or that of the window it is a
    /// dialog of. The one that showed is behind it from now on. Returns
    /// whether another did.
    pub fn turn_to(&mut self, window: &Window) -> bool {
        let root = self.root(window);
        let old = self.tabs.front_of(&root).clone();
        if !self.tabs.turn(&root) {
            return false;
        }
        self.stand_for(&root, &old);
        self.settle_tabs();
        true
    }

    /// `window` leaves the frame it shares, if it does: the one that shows
    /// there then stands where it did.
    pub(super) fn leave_tabs(&mut self, window: &Window) {
        match self.tabs.leave(window) {
            Some(next) => self.stand_for(&next, window),
            None => self.mark_behind(),
        }
    }

    /// Has `window` have a frame of its own again: of the size of the one it
    /// leaves, with its corner at `at`, or a step down and to the right of
    /// that one, and minimized as that is. Returns whether it shared one.
    pub fn take_out(&mut self, window: &Window, at: Option<Point<i32, Logical>>) -> bool {
        if self.tabs.tabs(window).len() < 2 {
            return false;
        }
        let front = self.tabs.front_of(window).clone();
        let of = self
            .framed(&front)
            .map(|front| (front.free_corner(), front.free_size(), front.minimized));
        let on = self.framed(&front).map(|front| front.screen.clone());
        let on = self.screens().into_iter().find(|(name, _)| Some(name) == on.as_ref());
        let work = on.map(|screen| self.work_of(&screen));
        self.leave_tabs(window);
        let theme = self.dress.theme;
        let Some(((corner, size, minimized), index)) = of.zip(self.index(window)) else {
            return false;
        };
        let framed = &mut self.framed[index];
        // A step on, but no further than the taskbar, if the whole fits.
        let steps = || {
            let next: Point<i32, Logical> = corner? + Point::from((STEP, STEP));
            let Some((work, size)) = work.zip(size) else { return Some(next) };
            let last = work.loc + Point::from((work.size.w - size.w, work.size.h - size.h));
            Some((next.x.min(last.x).max(work.loc.x), next.y.min(last.y).max(work.loc.y)).into())
        };
        let at = at.or_else(steps).unwrap_or(framed.at);
        (framed.zone, framed.full, framed.minimized) = (None, false, minimized);
        (framed.home, framed.came, framed.aside) = (None, None, None);
        (framed.at, framed.catches_up) = (at, None);
        if framed.layout.shape != Shape::Normal {
            // It goes there once its program has drawn it with a frame's
            // sides.
            framed.restore = Restore { at: Some(at), frame: size };
            framed.back = size.map(|frame| Back { at, frame });
        }
        if let Some(toplevel) = framed.window.toplevel() {
            let bar = TitleBar::of(&framed.window).told();
            let size = size.map(|size| {
                let within = Margins::of(&theme, Shape::Normal, bar).within((size.w, size.h));
                framed.fitted(&theme, bar, within, Lead::Fit)
            });
            toplevel.with_pending_state(|state| {
                state.states.unset(State::Maximized);
                state.states.unset(State::Fullscreen);
                tiled(&mut state.states, None);
                state.size = size;
            });
            toplevel.send_pending_configure();
        }
        let width = self.framed[index].layout.frame.w;
        self.framed[index].at = self.reachable(at, width);
        self.put_family(window);
        self.settle_tabs();
        true
    }

    /// Puts `window` and its dialogs where they are to be, in front.
    fn put_family(&mut self, window: &Window) {
        for member in self.family_of(window) {
            if let Some(index) = self.index(&member) {
                self.put(index);
            }
            if self.space.element_location(&member).is_some() {
                self.space.raise_element(&member, false);
            }
        }
    }

    /// `window` is in front of the frame in which `old` was: it stands there
    /// as that did, under the windows that lay over it.
    fn stand_for(&mut self, window: &Window, old: &Window) {
        let went = self.family_of(old);
        let over = self.space.elements().skip_while(|other| *other != old).skip(1);
        let over: Vec<Window> = over.filter(|other| !went.contains(other)).cloned().collect();
        if let (Some(front), Some(index)) = (self.index(old), self.index(window)) {
            self.follow(index, front);
        }
        self.groups.stands_for(window, old);
        self.mark_behind();
        for member in &went {
            if let Some(index) = self.index(member) {
                self.put(index);
            }
        }
        self.put_family(window);
        for other in &over {
            self.space.raise_element(other, false);
        }
        self.restack();
    }

    /// Has the window at `index` stand and be asked for as the one at
    /// `front` is, and its dialogs go along.
    fn follow(&mut self, index: usize, front: usize) {
        if index == front {
            return;
        }
        let Ok([framed, front]) = self.framed.get_disjoint_mut([index, front]) else { return };
        let before = framed.at;
        framed.stand_as(front);
        let (by, window) = (framed.at - before, framed.window.clone());
        let (screen, desk) = (framed.screen.clone(), framed.desk);
        let (minimized, everywhere) = (framed.minimized, front.everywhere());
        framed.ask_as(&self.dress.theme, front);
        Windows::everywhere_as(&window, everywhere);
        for dialog in self.family_of(&window).into_iter().skip(1) {
            let Some(framed) = self.framed_mut(&dialog) else { continue };
            framed.at += by;
            (framed.screen, framed.desk) = (screen.clone(), desk);
            framed.minimized = minimized;
        }
    }

    /// Marks the windows that another tab shows in the place of, and takes
    /// those from the screens that came to be so.
    fn mark_behind(&mut self) {
        let shows = |window: &Window| self.tabs.front_of(window) == window;
        let behind = |framed: &Framed| !self.with_parents(&framed.window).all(shows);
        let behind: Vec<bool> = self.framed.iter().map(behind).collect();
        let mut turned = Vec::new();
        for (index, (framed, behind)) in self.framed.iter_mut().zip(behind).enumerate() {
            if core::mem::replace(&mut framed.behind, behind) != behind {
                turned.push(index);
            }
        }
        turned.into_iter().for_each(|index| self.put(index));
    }

    /// The windows that go no longer with most of those they share a frame
    /// with leave it, each for a frame of its own. Returns whether any did.
    pub fn part_strangers(&mut self) -> bool {
        let mut parted = false;
        let fronts: Vec<Window> = self.tabs.fronts().cloned().collect();
        for front in &fronts {
            let tabs = self.tabs.tabs(front);
            let keys: Vec<Option<Key>> = tabs.iter().map(|tab| self.tab_key(tab)).collect();
            let alike = |key: &&Option<Key>| {
                let count = keys.iter().filter(|other| *other == *key).count();
                (key.is_some(), count)
            };
            // Of two as common, the one of the earlier tab.
            let common = keys.iter().rev().max_by_key(alike).cloned().flatten();
            let strange = |key: &Option<Key>| key.is_none() || *key != common;
            let leaving = tabs.iter().zip(&keys).filter(|(_, key)| strange(key));
            let leaving: Vec<Window> = leaving.map(|(tab, _)| tab.clone()).collect();
            for window in &leaving {
                parted |= self.take_out(window, None);
            }
        }
        parted
    }

    /// Settles the tabs of every frame: those that go together no more part,
    /// the ones behind stand as the one in front does, and each frame's bar
    /// has the tabs there are. Returns whether anything that shows changed.
    pub fn settle_tabs(&mut self) -> bool {
        let shows_alone = |framed: &Framed| tabs_protocol::always(&framed.window);
        let has_bar = |framed: &Framed| framed.tabs.is_some() || framed.behind;
        let any = |framed: &Framed| shows_alone(framed) || has_bar(framed);
        if self.tabs.is_empty() && self.touch.is_none() && !self.framed.iter().any(any) {
            return false;
        }
        self.mark_behind();
        let fronts: Vec<Window> = self.tabs.fronts().cloned().collect();
        for front in &fronts {
            let Some(at) = self.index(front).filter(|at| self.framed[*at].resize.is_none()) else {
                continue;
            };
            let tabs: Vec<usize> =
                self.tabs.tabs(front).iter().filter_map(|tab| self.index(tab)).collect();
            tabs.into_iter().for_each(|index| self.follow(index, at));
        }
        let mut changed = false;
        for index in 0..self.framed.len() {
            changed |= self.settle_bar_of(index);
        }
        changed
    }

    /// The bar of tabs that the frame of the window at `index` is to have.
    fn bar_of(&self, index: usize) -> Option<Bar> {
        let framed = &self.framed[index];
        let window = &framed.window;
        let tabs = self.tabs.tabs(window);
        let alone = tabs.len() < 2;
        let touch = self.touch.as_ref().filter(|(on, _)| on == window);
        let touch = touch.map_or_default(|(_, touch)| *touch);
        // A window that is alone has a bar while a tab is held over it, for
        // the line that shows where the tab goes.
        let has = !alone || tabs_protocol::always(window) || touch.place.is_some();
        if framed.behind || framed.parent.is_some() || !has {
            return None;
        }
        let shown = |tab: &Window| {
            let title = self.framed(tab).map(|framed| framed.title_shown().into_owned());
            (title.unwrap_or_default(), TitleBar::of(tab).hints().edited)
        };
        let row = Row {
            count: tabs.len(),
            front: tabs.iter().position(|tab| tab == window).unwrap_or(0),
            first: self.tabs.first(window),
            plus: tabs_protocol::makes_tabs(window),
            mirrored: self.mirrored,
        };
        Some(Bar { row, tabs: tabs.iter().map(shown).collect(), touch })
    }

    /// Settles the bar of tabs of the window at `index`. Returns whether it
    /// changed.
    fn settle_bar_of(&mut self, index: usize) -> bool {
        let bar = self.bar_of(index);
        if self.framed[index].tabs == bar {
            return false;
        }
        let row = bar.as_ref().map(Bar::row);
        self.framed[index].tabs = bar;
        self.lay_tabs(index, row);
        let window = self.framed[index].window.clone();
        let Some(laid) = self.framed[index].layout.tabs else { return true };
        // The bar scrolls to a tab that is turned to, and never past the
        // last.
        let first = match laid.row() {
            row if self.tabs.seeks(&window) => laid.first_for(row.front),
            row => row.first,
        };
        self.tabs.scroll(&window, first);
        if let Some(bar) = &mut self.framed[index].tabs {
            bar.row.first = first;
        }
        self.lay_tabs(index, row.map(|row| Row { first, ..row }));
        true
    }

    /// Lays the frame of the window at `index` out with the tabs of `row`.
    /// A bar of tabs takes no room of the window's.
    fn lay_tabs(&mut self, index: usize, row: Option<Row>) {
        let theme = self.dress.theme;
        let framed = &mut self.framed[index];
        framed.layout = framed.layout.with_tabs(&theme, row);
    }

    /// The bars of tabs run from the right for `mirrored`, as the person
    /// reads.
    pub fn mirror_tabs(&mut self, mirrored: bool) {
        if self.mirrored != mirrored {
            self.mirrored = mirrored;
            self.settle_tabs();
        }
    }

    /// Whether the bars of tabs run from the right.
    pub fn tabs_mirrored(&self) -> bool {
        self.mirrored
    }

    /// The person's hand is on the bar of tabs of a window as `touch` says,
    /// or on none.
    pub fn touch_tabs(&mut self, touch: Option<(Window, Touch)>) {
        if self.touch != touch {
            self.touch = touch;
            self.settle_tabs();
        }
    }

    /// Where each window with a bar is among its tabs, and how many windows
    /// of other frames go with it.
    pub fn told_of_tabs(&self) -> Vec<(Window, [u32; 3])> {
        if !self.framed.iter().any(|framed| tabs_protocol::hears(&framed.window)) {
            return Vec::new();
        }
        let keys: Vec<Option<Key>> =
            self.framed.iter().map(|framed| self.tab_key(&framed.window)).collect();
        let told = self
            .framed
            .iter()
            .zip(&keys)
            .filter(|(framed, _)| tabs_protocol::hears(&framed.window));
        told.map(|(framed, key)| {
            let tabs = self.tabs.tabs(&framed.window);
            let place = tabs.iter().position(|tab| *tab == framed.window).unwrap_or(0);
            let alike = keys.iter().filter(|other| key.is_some() && *other == key).count();
            let others = alike.saturating_sub(tabs.len());
            // None is more than the windows there are.
            (framed.window.clone(), [place as u32, tabs.len() as u32, others as u32])
        })
        .collect()
    }
}
