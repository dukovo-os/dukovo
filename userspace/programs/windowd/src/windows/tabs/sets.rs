// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which windows share a frame, in which order, and which of them shows.
//!
//! A set has two windows or more: a window alone in its frame is in none.
//! Nothing here knows what a window is, so that every rule of the order is
//! tried with numbers. Where a tab goes is said as a place between tabs: `n`
//! is before the tab of that number, and the count after the last.

use window_protocols::tabs::TABS_MOST;

/// A tab as it is kept with its window's place, to be put back later.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Saved {
    /// The number of its frame's set.
    pub set: u32,
    /// Which tab of the set it was.
    pub place: u32,
    /// Whether it was the one that showed.
    pub front: bool,
}

/// The windows of one frame.
#[derive(Debug)]
struct Set<W> {
    number: u32,
    tabs: Vec<W>,
    /// The tabs that opened beside another, each with that one.
    beside: Vec<(W, W)>,
    /// The one that shows, by its place.
    front: usize,
    /// The first that the bar shows.
    first: usize,
    /// Whether the bar has yet to scroll to the one that shows.
    seek: bool,
}

/// The sets of all frames.
#[derive(Debug)]
pub struct Sets<W> {
    all: Vec<Set<W>>,
    /// The windows that were put back from a kept place, with the tab each
    /// was: those that come later join them by it.
    came: Vec<(W, Saved)>,
    /// The largest number that a set has had.
    last: u32,
    /// The largest number that one had before this run.
    before: u32,
}

impl<W> Default for Sets<W> {
    fn default() -> Sets<W> {
        Sets { all: Vec::new(), came: Vec::new(), last: 0, before: 0 }
    }
}

impl<W: Clone + PartialEq> Sets<W> {
    /// Whether no frame has more than one window.
    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    fn of(&self, window: &W) -> Option<&Set<W>> {
        self.all.iter().find(|set| set.tabs.contains(window))
    }

    fn of_mut(&mut self, window: &W) -> Option<&mut Set<W>> {
        self.all.iter_mut().find(|set| set.tabs.contains(window))
    }

    /// The window that shows of the frame `window` is in: itself, for one
    /// that is alone.
    pub fn front_of<'a>(&'a self, window: &'a W) -> &'a W {
        self.of(window).map_or(window, |set| &set.tabs[set.front])
    }

    /// The windows of the frame `window` is in, in their order.
    pub fn tabs<'a>(&'a self, window: &'a W) -> &'a [W] {
        self.of(window).map_or(core::slice::from_ref(window), |set| &set.tabs)
    }

    /// The window of each set that shows.
    pub fn fronts(&self) -> impl Iterator<Item = &W> {
        self.all.iter().map(|set| &set.tabs[set.front])
    }

    /// The first tab that the bar of the frame of `window` shows.
    pub fn first(&self, window: &W) -> usize {
        self.of(window).map_or(0, |set| set.first)
    }

    /// Whether that bar has yet to scroll to the tab in front.
    pub fn seeks(&self, window: &W) -> bool {
        self.of(window).is_some_and(|set| set.seek)
    }

    /// That bar shows the tabs from `first` on. Returns whether that is a
    /// change.
    pub fn scroll(&mut self, window: &W, first: usize) -> bool {
        self.of_mut(window).is_some_and(|set| {
            set.seek = false;
            core::mem::replace(&mut set.first, first) != first
        })
    }

    /// Has `window` be the one that shows of its frame. Returns whether
    /// another did.
    pub fn turn(&mut self, window: &W) -> bool {
        self.of_mut(window).is_some_and(|set| {
            let at = set.tabs.iter().position(|tab| tab == window).unwrap_or(set.front);
            set.seek = true;
            core::mem::replace(&mut set.front, at) != at
        })
    }

    /// The window `by` tabs after `window` in its frame, round from the
    /// last to the first.
    pub fn beside(&self, window: &W, by: i32) -> Option<&W> {
        let set = self.of(window)?;
        let at = set.tabs.iter().position(|tab| tab == window)?;
        // A set has at most `TABS_MOST` tabs.
        let count = set.tabs.len() as i64;
        set.tabs.get((at as i64 + i64::from(by)).rem_euclid(count) as usize)
    }

    /// Whether the frame of `window` has room for one more.
    pub fn has_room(&self, window: &W) -> bool {
        self.tabs(window).len() < TABS_MOST
    }

    /// Puts `window` into the frame of `of`, which has room for it, at
    /// `place`, or after `of` and the tabs that opened beside that one before
    /// it, so that files opened at once keep their order. It is in no set before, and shows only once
    /// the frame is turned to it.
    pub fn put(&mut self, window: W, of: &W, place: Option<usize>) {
        let place_is_after = place.is_none();
        if self.of(of).is_none() {
            self.last = self.last.saturating_add(1);
            let tabs = vec![of.clone()];
            self.all.push(Set {
                number: self.last,
                tabs,
                beside: Vec::new(),
                front: 0,
                first: 0,
                seek: true,
            });
        }
        let Some(set) = self.of_mut(of) else { return };
        let place = place.unwrap_or_else(|| {
            let opened = set.tabs.iter().skip_while(|tab| *tab != of).skip(1);
            let is_beside = |tab: &&W| set.beside.iter().any(|(its, by)| its == *tab && by == of);
            let after =
                set.tabs.iter().position(|tab| tab == of).map_or(set.tabs.len(), |at| at + 1);
            after + opened.take_while(is_beside).count()
        });
        if place_is_after {
            set.beside.push((window.clone(), of.clone()));
        }
        let place = place.min(set.tabs.len());
        set.tabs.insert(place, window);
        if place <= set.front {
            set.front += 1;
        }
    }

    /// Moves `window` to `place` among the tabs of its frame. Returns
    /// whether that changes their order.
    pub fn reorder(&mut self, window: &W, place: usize) -> bool {
        let Some(set) = self.of_mut(window) else { return false };
        let Some(from) = set.tabs.iter().position(|tab| tab == window) else { return false };
        // The tabs after it move up as it leaves its place.
        let to = if place > from { place - 1 } else { place }.min(set.tabs.len() - 1);
        if to == from {
            return false;
        }
        let front = set.tabs[set.front].clone();
        let tab = set.tabs.remove(from);
        set.tabs.insert(to, tab);
        set.beside.retain(|(tab, _)| tab != window);
        set.front = set.tabs.iter().position(|tab| *tab == front).unwrap_or(to);
        true
    }

    /// `window` leaves its frame. Returns the window that shows there now,
    /// if it was the one that did: the one after it, or else the one before.
    pub fn leave(&mut self, window: &W) -> Option<W> {
        self.came.retain(|(came, _)| came != window);
        let at = self.all.iter().position(|set| set.tabs.contains(window))?;
        let set = &mut self.all[at];
        let from = set.tabs.iter().position(|tab| tab == window)?;
        let shown = from == set.front;
        set.tabs.remove(from);
        set.beside.retain(|(tab, of)| tab != window && of != window);
        if from < set.front || set.front == set.tabs.len() {
            set.front -= 1;
        }
        set.seek |= shown;
        let next = shown.then(|| set.tabs[set.front].clone());
        if set.tabs.len() < 2 {
            self.all.remove(at);
        }
        next
    }

    /// The tab `window` is, as it is kept with its place: the one it was,
    /// for one that came back and has met none of the others yet.
    pub fn kept(&self, window: &W) -> Option<Saved> {
        let Some(set) = self.of(window) else {
            return self.came.iter().find(|(came, _)| came == window).map(|(_, saved)| *saved);
        };
        let at = set.tabs.iter().position(|tab| tab == window)?;
        Some(Saved { set: set.number, place: at as u32, front: at == set.front })
    }

    /// Sets made from now on have numbers above `used`.
    pub fn number_after(&mut self, used: u32) {
        self.last = self.last.max(used);
        self.before = self.before.max(used);
    }

    /// Whether `saved` was kept by a run before this one: the windows of its
    /// frame come back one by one.
    pub fn is_of_before(&self, saved: Saved) -> bool {
        saved.set <= self.before
    }

    /// `window`, which is alone, came back as the tab `saved`. Returns a
    /// window that shared the frame with it, was there before it and has room
    /// beside it, and the place it has there.
    pub fn came_back(&mut self, window: &W, saved: Saved) -> Option<(W, usize)> {
        let was = |tab: &W| {
            let its = self.came.iter().find(|(came, _)| came == tab);
            its.map(|(_, was)| was).filter(|was| was.set == saved.set).map(|was| was.place)
        };
        let met = self.came.iter().find(|(tab, was)| was.set == saved.set && self.has_room(tab));
        let met = met.map(|(tab, _)| {
            let after = |tab: &W| was(tab).is_some_and(|place| place > saved.place);
            let tabs = self.tabs(tab);
            (tab.clone(), tabs.iter().position(after).unwrap_or(tabs.len()))
        });
        // It may have closed alone while the others stayed.
        let stayed = self.all.iter().find(|set| set.number == saved.set);
        let met = met.or_else(|| {
            let tab = stayed?.tabs.first().filter(|tab| self.has_room(tab))?;
            Some((tab.clone(), saved.place as usize))
        });
        self.came.push((window.clone(), saved));
        met
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A frame with the tabs 1, 2 and 3, of which the second shows.
    fn three() -> Sets<u8> {
        let mut sets = Sets::default();
        sets.put(2, &1, None);
        sets.put(3, &2, None);
        sets.turn(&2);
        sets
    }

    #[test]
    fn a_window_alone_is_the_one_that_shows_and_in_no_set() {
        let sets = Sets::<u8>::default();
        assert_eq!((sets.front_of(&7), sets.tabs(&7)), (&7, &[7][..]));
        assert_eq!((sets.beside(&7, 1), sets.kept(&7)), (None, None));
        assert!(sets.is_empty());
    }

    #[test]
    fn a_new_tab_is_after_those_opened_beside_the_same_one_and_does_not_show() {
        let mut sets = three();
        sets.put(4, &1, None);
        assert_eq!((sets.tabs(&3), sets.front_of(&3)), (&[1, 2, 4, 3][..], &2));
        sets.put(5, &1, Some(0));
        sets.put(6, &1, Some(99));
        assert_eq!((sets.tabs(&3), sets.front_of(&3)), (&[5, 1, 2, 4, 3, 6][..], &2));
    }

    #[test]
    fn tabs_opened_beside_the_same_one_keep_their_order() {
        let mut sets = Sets::default();
        for tab in 2..=4 {
            sets.put(tab, &1, None);
        }
        assert_eq!(sets.tabs(&1), &[1, 2, 3, 4]);
        // The person put it elsewhere, so it begins a row of its own.
        assert!(sets.reorder(&3, 0));
        sets.put(5, &1, None);
        assert_eq!(sets.tabs(&1), &[3, 1, 2, 4, 5]);
        sets.put(6, &2, None);
        assert_eq!(sets.tabs(&1), &[3, 1, 2, 6, 4, 5]);
    }

    #[test]
    fn the_tab_after_the_one_that_goes_shows_and_else_the_one_before() {
        let mut sets = three();
        assert_eq!(sets.leave(&1), None);
        assert_eq!((sets.tabs(&3), sets.front_of(&3)), (&[2, 3][..], &2));
        let mut sets = three();
        assert_eq!(sets.leave(&2), Some(3));
        assert_eq!(sets.leave(&3), Some(1));
        assert!(sets.is_empty());
        let mut sets = three();
        sets.turn(&3);
        assert_eq!(sets.leave(&3), Some(2));
    }

    #[test]
    fn next_and_previous_go_round() {
        let sets = three();
        assert_eq!((sets.beside(&3, 1), sets.beside(&1, -1)), (Some(&1), Some(&3)));
        assert_eq!(sets.beside(&1, i32::MIN), sets.beside(&1, i32::MIN + 3));
        assert_eq!(sets.beside(&1, 4), Some(&2));
    }

    #[test]
    fn a_tab_goes_to_the_place_it_is_let_go_at_and_the_same_one_shows() {
        let mut sets = three();
        assert!(!sets.reorder(&1, 0) && !sets.reorder(&1, 1));
        assert!(sets.reorder(&1, 3));
        assert_eq!((sets.tabs(&1), sets.front_of(&1)), (&[2, 3, 1][..], &2));
        assert!(sets.reorder(&1, 0));
        assert_eq!((sets.tabs(&1), sets.front_of(&1)), (&[1, 2, 3][..], &2));
        assert!(!sets.reorder(&9, 0));
    }

    #[test]
    fn a_frame_has_no_more_tabs_than_the_protocol_allows() {
        let mut sets = Sets::default();
        for tab in 1..TABS_MOST as u32 {
            assert!(sets.has_room(&0));
            sets.put(tab, &0, None);
        }
        assert!(!sets.has_room(&0) && sets.has_room(&1000));
    }

    #[test]
    fn tabs_that_come_back_in_any_order_are_in_the_order_they_were() {
        let mut sets = Sets::default();
        sets.number_after(5);
        let saved = |place| Saved { set: 3, place, front: place == 1 };
        for (window, place) in [(12, 2), (10, 0), (11, 1)] {
            if let Some((of, at)) = sets.came_back(&window, saved(place)) {
                sets.put(window, &of, Some(at));
            }
        }
        assert_eq!(sets.tabs(&11), [10, 11, 12]);
        assert_eq!(sets.kept(&10).map(|kept| (kept.set, kept.place)), Some((6, 0)));
        // Those of another frame go by themselves.
        assert_eq!(sets.came_back(&20, Saved { set: 4, place: 0, front: true }), None);
        assert_eq!(sets.kept(&20).map(|kept| kept.set), Some(4));
    }
}
