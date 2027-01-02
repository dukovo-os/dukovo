// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Windows as tabs, on a platform with no screen: the frames that windows
//! share, kept by windowd's rules, with a person who opens windows as tabs
//! only where the app prefers it. Where a test finds other tabs than windowd
//! has, compare with its `windows/tabs.rs`.

use std::collections::HashMap;

use window_protocols::tabs::TABS_MOST;

use super::{Headless, Role};
use crate::{Event, PlatformError, TabAct, TabGroup, TabPlace, Tabbing, WindowId};

/// The frames with several windows.
#[derive(Debug, Default)]
pub(super) struct Frames {
    all: Vec<Frame>,
    /// The windows that had the keyboard, the last that did last.
    used: Vec<WindowId>,
    /// Where each window was last told that it is.
    told: HashMap<WindowId, TabPlace>,
}

/// A frame's windows in the order of their tabs, two at the least.
#[derive(Debug)]
struct Frame {
    tabs: Vec<WindowId>,
    front: usize,
}

impl Frames {
    fn at(&self, window: WindowId) -> Option<usize> {
        self.all.iter().position(|frame| frame.tabs.contains(&window))
    }

    fn of(&self, window: WindowId) -> Option<&Frame> {
        self.all.iter().find(|frame| frame.tabs.contains(&window))
    }

    fn tabs(&self, window: WindowId) -> Vec<WindowId> {
        self.of(window).map_or_else(|| vec![window], |frame| frame.tabs.clone())
    }

    /// The window that shows of the frame `window` is in.
    fn front(&self, window: WindowId) -> WindowId {
        self.of(window).map_or(window, |frame| frame.tabs[frame.front])
    }

    /// Whether another tab shows in the place of `window`.
    pub(super) fn is_behind(&self, window: WindowId) -> bool {
        self.front(window) != window
    }

    /// `window` has the keyboard.
    pub(super) fn used(&mut self, window: WindowId) {
        self.used.retain(|used| *used != window);
        self.used.push(window);
    }

    /// Has the frame of `window` show it.
    fn turn_to(&mut self, window: WindowId) {
        if let Some(at) = self.at(window) {
            let frame = &mut self.all[at];
            frame.front = frame.tabs.iter().position(|tab| *tab == window).unwrap_or(0);
        }
    }

    /// `window` is the tab after `beside`, whose frame has room for it and
    /// goes on showing what it does.
    fn join(&mut self, window: WindowId, beside: WindowId) {
        let at = self.at(beside).unwrap_or_else(|| {
            self.all.push(Frame { tabs: vec![beside], front: 0 });
            self.all.len() - 1
        });
        let frame = &mut self.all[at];
        let after = frame.tabs.iter().position(|tab| *tab == beside).unwrap_or(0) + 1;
        frame.tabs.insert(after, window);
        if after <= frame.front {
            frame.front += 1;
        }
    }

    /// `window` leaves its frame: the tab after it shows there, or else the
    /// one before. Returns the one that shows, if it shared a frame.
    fn leave(&mut self, window: WindowId) -> Option<WindowId> {
        let at = self.at(window)?;
        let frame = &mut self.all[at];
        let place = frame.tabs.iter().position(|tab| *tab == window)?;
        frame.tabs.remove(place);
        if place < frame.front || frame.front == frame.tabs.len() {
            frame.front -= 1;
        }
        let front = frame.tabs[frame.front];
        if frame.tabs.len() < 2 {
            self.all.remove(at);
        }
        Some(front)
    }
}

impl Headless {
    /// The windows that share the frame of `window`, in the order of their
    /// tabs: itself alone, for one that shares none.
    pub fn tabs(&self, window: WindowId) -> Vec<WindowId> {
        self.frames.tabs(window)
    }

    /// What the app said of `window` and its tabs, if it may be one.
    pub fn tab_group(&self, window: WindowId) -> Option<&TabGroup> {
        self.windows.get(&window)?.tabs.as_ref()
    }

    /// The other windows that go with `window`, in the order they opened: of
    /// its group, and private or not as it is.
    fn goes_with(&self, window: WindowId) -> Vec<WindowId> {
        let of = |window: WindowId| {
            let tabs = self.tab_group(window).filter(|tabs| tabs.tabbing != Tabbing::Never)?;
            Some((&tabs.name, self.windows.get(&window)?.hints.private))
        };
        let Some(own) = of(window) else { return Vec::new() };
        let others = self.windows.keys().copied().filter(|other| *other != window);
        others.filter(|other| of(*other) == Some(own)).collect()
    }

    /// `window` has just opened, as `tabs` of its group asks: a tab beside
    /// the window it names, or the one of its group that was used last of
    /// those that show.
    pub(super) fn open_as_tab(&mut self, window: WindowId, tabs: Option<&TabGroup>) {
        let Some(tabs) = tabs else { return };
        let mut others = self.goes_with(window);
        others.retain(|other| self.tabs(*other).len() < TABS_MOST);
        let named = tabs.beside.filter(|beside| self.windows.contains_key(beside));
        let beside = match named {
            Some(beside) => Some(beside).filter(|beside| others.contains(beside)),
            None if tabs.tabbing == Tabbing::Preferred => {
                others.retain(|other| !self.frames.is_behind(*other));
                let used = |other: &WindowId| self.frames.used.iter().position(|it| it == other);
                others.into_iter().max_by_key(used)
            }
            None => None,
        };
        if let Some(beside) = beside {
            let front = self.frames.front(beside);
            self.frames.join(window, beside);
            self.frames.turn_to(window);
            self.stands_as(window, front);
            self.gives_keyboard(window);
        }
        self.frames.used(window);
        self.tell_tabs();
    }

    /// The window `front` is resized, fills the screen or is kept above: the
    /// tabs behind it are as it is.
    pub(super) fn frame_changed(&mut self, front: WindowId) {
        if self.frames.is_behind(front) {
            return;
        }
        for tab in self.frames.tabs(front).into_iter().filter(|tab| *tab != front) {
            self.stands_as(tab, front);
        }
    }

    /// Has `window` be as large as `front`, the tab whose place it is in or
    /// behind, and fill the screen or be kept above if that does.
    fn stands_as(&mut self, window: WindowId, front: WindowId) {
        let Some(front) = self.windows.get(&front) else { return };
        let (size, full, above) = (front.size, front.before_full, front.above);
        let Some(its) = self.windows.get_mut(&window) else { return };
        (its.before_full, its.above) = (full, above);
        self.configure(window, size);
    }

    /// The tab `front` shows in its frame from now on: those that share it
    /// hear whether they can be seen, and the keyboard goes along if the
    /// person `works` there.
    fn turned(&mut self, front: WindowId, works: bool) {
        if let Some(size) = self.windows.get(&front).map(|its| its.size) {
            self.configure(front, size);
        }
        if works {
            self.gives_keyboard(front);
        }
    }

    fn gives_keyboard(&mut self, window: WindowId) {
        if self.active == Some(window) {
            return;
        }
        if let Some(before) = self.active.replace(window) {
            self.push(Event::Focus { window: before, focused: false });
        }
        self.push(Event::Focus { window, focused: true });
        self.frames.used(window);
    }

    /// Whether the person works in the frame of `window`, or in no window.
    fn works_in(&self, window: WindowId) -> bool {
        self.active.is_none_or(|active| self.frames.tabs(window).contains(&active))
    }

    /// Tells the app where its windows are among their tabs, each if that is
    /// another place than it was told.
    fn tell_tabs(&mut self) {
        let mut windows: Vec<WindowId> = self.windows.keys().copied().collect();
        windows.retain(|window| self.tab_group(*window).is_some());
        for window in windows {
            let tabs = self.frames.tabs(window);
            let place = tabs.iter().position(|tab| *tab == window).unwrap_or(0);
            let others = (self.goes_with(window).len() + 1).saturating_sub(tabs.len());
            // A test has fewer windows than fill these.
            let place =
                TabPlace { place: place as u32, count: tabs.len() as u32, others: others as u32 };
            if self.frames.told.insert(window, place).unwrap_or_default() != place {
                self.push(Event::Tabs { window, place });
            }
        }
    }

    /// `window` closes: another tab shows in its place.
    pub(super) fn leaves_tabs(&mut self, window: WindowId) {
        let shown = !self.frames.is_behind(window);
        let works = self.active.take_if(|active| *active == window).is_some();
        let next = self.frames.leave(window);
        self.windows.remove(&window);
        self.frames.used.retain(|used| *used != window);
        self.frames.told.remove(&window);
        if let Some(next) = next.filter(|_| shown) {
            self.turned(next, works);
        }
        self.tell_tabs();
    }

    /// `window` says that it is private, or is no more: in a frame of others
    /// that are not as it is it has one of its own from now on, or, of two,
    /// the second has.
    pub(super) fn part_strangers(&mut self, window: WindowId) {
        let tabs = self.frames.tabs(window);
        let goes = self.goes_with(window);
        if tabs.iter().any(|tab| *tab != window && !goes.contains(tab)) {
            self.take_out(if tabs.len() == 2 { tabs[1] } else { window });
        }
        self.tell_tabs();
    }

    /// Has `window`, which shares a frame, have one of its own. The keyboard
    /// stays with it, if it has it.
    fn take_out(&mut self, window: WindowId) {
        let left = self.frames.leave(window);
        for front in left.into_iter().chain([window]) {
            self.turned(front, false);
        }
    }

    /// Does `act` with the tabs of the frame of `window`.
    pub(super) fn ask_of_tabs(
        &mut self,
        window: WindowId,
        act: TabAct,
    ) -> Result<(), PlatformError> {
        if !matches!(self.window_mut(window)?.role, Role::Toplevel) {
            return Err(PlatformError::Lacks("tabs of what is no window of its own"));
        }
        match act {
            TabAct::ShowNext => self.turn(window, 1),
            TabAct::ShowPrevious => self.turn(window, self.frames.tabs(window).len() - 1),
            TabAct::MoveOut => self.take_out(window),
            TabAct::MergeAll => self.merge(window),
        }
        self.tell_tabs();
        Ok(())
    }

    /// Turns the frame of `window` by so many tabs on.
    fn turn(&mut self, window: WindowId, by: usize) {
        let (tabs, front) = (self.frames.tabs(window), self.frames.front(window));
        let at = tabs.iter().position(|tab| *tab == front).unwrap_or(0);
        let next = tabs[(at + by) % tabs.len()];
        if next == front {
            return;
        }
        let works = self.works_in(window);
        self.frames.turn_to(next);
        self.turned(next, works);
    }

    /// Gathers the windows that go with `window` in its frame, after the
    /// tabs that are there.
    fn merge(&mut self, window: WindowId) {
        let front = self.frames.front(window);
        for other in self.goes_with(window) {
            let tabs = self.frames.tabs(window);
            if tabs.contains(&other) || tabs.len() == TABS_MOST {
                continue;
            }
            self.frames.leave(other);
            self.frames.join(other, tabs[tabs.len() - 1]);
        }
        self.turned(front, self.works_in(window));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Claim, Hints, Platform, Size, WindowOptions};

    /// The options of a window of the group `name`.
    fn of_group(name: &str, tabbing: Tabbing) -> WindowOptions {
        let tabs = TabGroup { tabbing, name: name.to_owned(), ..TabGroup::default() };
        let size = Size { width: 400, height: 300 };
        WindowOptions { size, tabs: Some(tabs), ..WindowOptions::default() }
    }

    fn open<const N: usize>(platform: &mut Headless, options: [WindowOptions; N]) -> [WindowId; N] {
        options.map(|options| platform.open(&options).unwrap())
    }

    /// Whether each of `windows` was last told that nobody can see it.
    fn hidden<const N: usize>(platform: &mut Headless, windows: [WindowId; N]) -> [bool; N] {
        let events = platform.events();
        windows.map(|window| {
            let state = |event: &Event| match event {
                Event::Configure { window: of, state, .. } if *of == window => {
                    Some(state.suspended)
                }
                _ => None,
            };
            events.iter().rev().find_map(state).expect("the window was not configured")
        })
    }

    #[test]
    fn a_window_that_prefers_it_is_the_tab_that_shows_and_the_one_beside_it_after_it_closes() {
        let mut platform = Headless::default();
        let tab = || of_group("notes", Tabbing::Preferred);
        let [one, two] = open(&mut platform, [tab(), tab()]);
        assert_eq!(platform.tabs(one), [one, two]);
        assert_eq!(hidden(&mut platform, [one, two]), [true, false]);
        platform.close(two);
        assert_eq!(platform.tabs(one), [one]);
        assert_eq!(hidden(&mut platform, [one]), [false]);
        assert_eq!(platform.active, Some(one));
    }

    #[test]
    fn windows_of_other_groups_and_private_ones_do_not_go_together() {
        let mut platform = Headless::default();
        let private = Hints { private: true, ..Hints::default() };
        let windows = [
            of_group("notes", Tabbing::Automatic),
            of_group("notes", Tabbing::Automatic),
            of_group("timers", Tabbing::Preferred),
            WindowOptions { hints: private, ..of_group("notes", Tabbing::Preferred) },
            of_group("notes", Tabbing::Never),
        ];
        let [one, two, timer, private, never] = open(&mut platform, windows);
        for window in [one, two, timer, private, never] {
            assert_eq!(platform.tabs(window), [window]);
        }
        platform.act_on_tabs(two, TabAct::MergeAll).unwrap();
        assert_eq!(platform.tabs(one), [two, one]);
        assert_eq!(platform.tabs(private), [private]);
    }

    #[test]
    fn it_opens_beside_the_window_of_its_group_that_was_used_last_and_is_as_large() {
        let mut platform = Headless::default();
        let tab = || of_group("notes", Tabbing::Automatic);
        let [one, _two, timer] =
            open(&mut platform, [tab(), tab(), of_group("timers", Tabbing::Automatic)]);
        platform.activate(one, Claim::Person).unwrap();
        platform.activate(timer, Claim::Person).unwrap();
        platform.resize(one, Size { width: 700, height: 500 }).unwrap();
        let [three] = open(&mut platform, [of_group("notes", Tabbing::Preferred)]);
        assert_eq!(platform.tabs(three), [one, three]);
        assert_eq!(platform.windows[&three].size, Size { width: 700, height: 500 });
        // What is done to the tab that shows is done to its frame.
        platform.resize(three, Size { width: 500, height: 400 }).unwrap();
        assert_eq!(platform.windows[&one].size, Size { width: 500, height: 400 });
        platform.set_full_screen(three, true).unwrap();
        assert!(platform.is_full_screen(one));
        // One that names a window it does not go with opens alone.
        let mut beside = of_group("notes", Tabbing::Preferred);
        beside.tabs.as_mut().unwrap().beside = Some(timer);
        let [four] = open(&mut platform, [beside]);
        assert_eq!(platform.tabs(four), [four]);
    }

    #[test]
    fn a_tab_that_turns_private_leaves_the_frame() {
        let mut platform = Headless::default();
        let tab = || of_group("notes", Tabbing::Preferred);
        let [one, two, three] = open(&mut platform, [tab(), tab(), tab()]);
        let private = Hints { private: true, ..Hints::default() };
        platform.set_hints(one, private).unwrap();
        assert_eq!((platform.tabs(one), platform.tabs(two)), (vec![one], vec![two, three]));
        assert_eq!(hidden(&mut platform, [one]), [false]);
        // Of two, neither with more like it, the first keeps the frame.
        platform.set_hints(two, private).unwrap();
        assert_eq!((platform.tabs(two), platform.tabs(three)), (vec![two], vec![three]));
        assert_eq!(platform.active, Some(three));
    }

    #[test]
    fn a_frame_the_person_does_not_work_in_leaves_the_keyboard_and_says_nothing_twice() {
        let mut platform = Headless::default();
        let tab = || of_group("notes", Tabbing::Preferred);
        let [one, two, other] =
            open(&mut platform, [tab(), tab(), of_group("timers", Tabbing::Automatic)]);
        platform.activate(other, Claim::Person).unwrap();
        platform.events();
        platform.act_on_tabs(two, TabAct::ShowNext).unwrap();
        assert_eq!((platform.active, platform.frames.front(two)), (Some(other), one));
        platform.close(one);
        assert_eq!(platform.active, Some(other));
        let told = |events: Vec<Event>| {
            events.iter().filter(|event| matches!(event, Event::Tabs { .. })).count()
        };
        // Only the one that is alone again hears of a place, and hears once.
        assert_eq!(told(platform.events()), 1);
        platform.act_on_tabs(two, TabAct::MoveOut).unwrap();
        assert_eq!(told(platform.events()), 0);
    }

    #[test]
    fn a_frame_takes_no_more_tabs_than_windowd_s() {
        let mut platform = Headless::default();
        let tab = || of_group("notes", Tabbing::Preferred);
        let [first] = open(&mut platform, [tab()]);
        for _ in 0..TABS_MOST {
            platform.open(&tab()).unwrap();
        }
        assert_eq!(platform.tabs(first).len(), TABS_MOST);
        platform.act_on_tabs(first, TabAct::MergeAll).unwrap();
        assert_eq!(platform.tabs(first).len(), TABS_MOST);
    }

    #[test]
    fn a_frame_turns_round_and_a_tab_moves_out_of_it() {
        let mut platform = Headless::default();
        let tab = || of_group("notes", Tabbing::Preferred);
        let [one, two, three] = open(&mut platform, [tab(), tab(), tab()]);
        platform.act_on_tabs(three, TabAct::ShowNext).unwrap();
        assert_eq!(hidden(&mut platform, [one, two, three]), [false, true, true]);
        platform.act_on_tabs(one, TabAct::ShowPrevious).unwrap();
        assert_eq!(hidden(&mut platform, [one, two, three]), [true, true, false]);
        platform.act_on_tabs(three, TabAct::MoveOut).unwrap();
        assert_eq!((platform.tabs(three), platform.tabs(two)), (vec![three], vec![one, two]));
        let last = platform.events().into_iter().rev().find_map(|event| match event {
            Event::Tabs { window, place } if window == three => Some(place),
            _ => None,
        });
        assert_eq!(last, Some(TabPlace { place: 0, count: 1, others: 2 }));
    }
}
