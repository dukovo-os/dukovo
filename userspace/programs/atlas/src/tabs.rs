// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The tabs of a window: their order, which one shows, which are pinned,
//! and those that were closed. What a tab holds is `T`; this module knows
//! only its place among the others.
//!
//! Pinned tabs stand before the others, whatever is moved, opened or closed.

/// How many closed tabs a window can open again.
const CLOSED: usize = 25;

/// Which tab, as long as the window lasts: its place changes, this does not.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TabId(pub u64);

/// One tab.
#[derive(Debug)]
pub struct Tab<T> {
    /// Which it is.
    pub id: TabId,
    /// Whether it is small and first, and closing the others leaves it.
    pub pinned: bool,
    /// What it holds.
    pub holds: T,
}

/// The tabs of a window, of which there is always one.
#[derive(Debug)]
pub struct Tabs<T> {
    all: Vec<Tab<T>>,
    /// The place of the one that shows.
    shown: usize,
    /// The next tab's number.
    next: u64,
    /// The tabs closed, the last one last.
    closed: Vec<Closed<T>>,
}

/// A tab that was closed, and where it stood.
#[derive(Debug)]
struct Closed<T> {
    at: usize,
    pinned: bool,
    holds: T,
}

/// Where a new tab goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Beside {
    /// Right behind the one that shows, which then shows it.
    Shown,
    /// Likewise, but the one that shows still does.
    Behind,
}

impl<T> Tabs<T> {
    /// One tab that holds `holds`.
    #[must_use]
    pub fn of(holds: T) -> Tabs<T> {
        let all = vec![Tab { id: TabId(0), pinned: false, holds }];
        Tabs { all, shown: 0, next: 1, closed: Vec::new() }
    }

    /// Each tab, from the first.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = &Tab<T>> {
        self.all.iter()
    }

    /// Each tab, from the first.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut Tab<T>> {
        self.all.iter_mut()
    }

    /// How many there are, never none.
    #[must_use]
    pub fn count(&self) -> usize {
        self.all.len()
    }

    /// The one that shows.
    #[must_use]
    pub fn shown(&self) -> &Tab<T> {
        &self.all[self.shown]
    }

    /// The one that shows.
    pub fn shown_mut(&mut self) -> &mut Tab<T> {
        &mut self.all[self.shown]
    }

    /// The tab `id`, unless it was closed.
    #[must_use]
    pub fn get(&self, id: TabId) -> Option<&Tab<T>> {
        self.all.iter().find(|tab| tab.id == id)
    }

    /// The tab `id`, unless it was closed.
    pub fn get_mut(&mut self, id: TabId) -> Option<&mut Tab<T>> {
        self.all.iter_mut().find(|tab| tab.id == id)
    }

    /// Where the tab `id` stands, from 0.
    #[must_use]
    pub fn place(&self, id: TabId) -> Option<usize> {
        self.all.iter().position(|tab| tab.id == id)
    }

    /// The tab `by` places after the tab `id`, or before it, and the first
    /// or the last one where the row ends.
    #[must_use]
    pub fn beside(&self, id: TabId, by: isize) -> TabId {
        let at = self.place(id).unwrap_or(self.shown);
        self.all[at.saturating_add_signed(by).min(self.all.len() - 1)].id
    }

    fn pinned(&self) -> usize {
        self.all.iter().take_while(|tab| tab.pinned).count()
    }

    fn put(&mut self, at: usize, pinned: bool, holds: T) -> TabId {
        let id = TabId(self.next);
        self.next += 1;
        // A pinned tab stands among the pinned, another behind them.
        let edge = self.pinned();
        let at = if pinned { at.min(edge) } else { at.max(edge) }.min(self.all.len());
        self.all.insert(at, Tab { id, pinned, holds });
        if at <= self.shown {
            self.shown += 1;
        }
        id
    }

    /// Opens a tab that holds `holds`.
    pub fn open(&mut self, holds: T, beside: Beside) -> TabId {
        let id = self.put(self.shown + 1, false, holds);
        if beside == Beside::Shown {
            self.show(id);
        }
        id
    }

    /// Puts a tab of another window at the place `at`, and shows it.
    pub fn take_in(&mut self, holds: T, at: usize) -> TabId {
        let id = self.put(at, false, holds);
        self.show(id);
        id
    }

    /// Shows the tab `id`, if it is there.
    pub fn show(&mut self, id: TabId) {
        if let Some(at) = self.place(id) {
            self.shown = at;
        }
    }

    /// Shows the tab `by` places on from the one that shows, around the
    /// ends.
    pub fn turn(&mut self, by: isize) {
        let count = self.all.len() as isize;
        self.shown = (self.shown as isize + by).rem_euclid(count) as usize;
    }

    /// Takes the tab `id` out, and gives what it holds: none for the last
    /// one, with which the window goes.
    pub fn take_out(&mut self, id: TabId) -> Option<T> {
        let at = self.place(id).filter(|_| self.all.len() > 1)?;
        Some(self.remove(at).holds)
    }

    fn remove(&mut self, at: usize) -> Tab<T> {
        let tab = self.all.remove(at);
        // The one behind it shows next, or the last one.
        if at < self.shown || self.shown == self.all.len() {
            self.shown = self.shown.saturating_sub(1);
        }
        tab
    }

    /// Closes the tab `id`, which can be opened again. Answers false, and
    /// keeps it, when it is the last one: the window goes with it.
    pub fn close(&mut self, id: TabId) -> bool {
        let Some(at) = self.place(id) else { return true };
        if self.all.len() == 1 {
            return false;
        }
        let Tab { pinned, holds, .. } = self.remove(at);
        self.closed.push(Closed { at, pinned, holds });
        if self.closed.len() > CLOSED {
            self.closed.remove(0);
        }
        true
    }

    /// Closes every tab but `id` and the pinned ones, and shows `id`.
    pub fn close_others(&mut self, id: TabId) {
        let others = self.all.iter().rev().filter(|tab| tab.id != id && !tab.pinned);
        for other in others.map(|tab| tab.id).collect::<Vec<_>>() {
            self.close(other);
        }
        self.show(id);
    }

    /// Whether a closed tab can be opened again.
    #[must_use]
    pub fn can_reopen(&self) -> bool {
        !self.closed.is_empty()
    }

    /// Opens the tab closed last where it stood, and shows it.
    pub fn reopen(&mut self) -> Option<TabId> {
        let Closed { at, pinned, holds } = self.closed.pop()?;
        let id = self.put(at, pinned, holds);
        self.show(id);
        Some(id)
    }

    /// Pins the tab `id`, behind the others that are, or lets it go, before
    /// those that are not.
    pub fn pin(&mut self, id: TabId, pinned: bool) {
        let Some(at) = self.place(id).filter(|&at| self.all[at].pinned != pinned) else { return };
        let edge = self.pinned();
        self.all[at].pinned = pinned;
        self.carry(at, if pinned { edge } else { edge - 1 });
    }

    /// Moves the tab `id` to the place `to`, or as near as it may stand:
    /// a pinned one among the pinned.
    pub fn move_to(&mut self, id: TabId, to: usize) {
        let Some(at) = self.place(id) else { return };
        let edge = self.pinned();
        let last = if self.all[at].pinned { edge - 1 } else { self.all.len() - 1 };
        let first = if self.all[at].pinned { 0 } else { edge };
        self.carry(at, to.clamp(first, last));
    }

    /// Moves the tab at `from` to the place `to`. The one that shows still
    /// does.
    fn carry(&mut self, from: usize, to: usize) {
        let shown = self.all[self.shown].id;
        let tab = self.all.remove(from);
        self.all.insert(to, tab);
        self.show(shown);
    }
}

#[cfg(test)]
mod tests {
    use super::{Beside, TabId, Tabs};

    /// The tabs' contents, the one that shows in brackets and the pinned
    /// ones with a star.
    fn row(tabs: &Tabs<char>) -> String {
        let shown = tabs.shown().id;
        let mark = |tab: &super::Tab<char>| {
            let star = if tab.pinned { "*" } else { "" };
            if tab.id == shown {
                format!("[{}{star}]", tab.holds)
            } else {
                format!("{}{star}", tab.holds)
            }
        };
        tabs.iter().map(mark).collect()
    }

    /// The tabs a to `last`, of which the last shows.
    fn to(last: char) -> Tabs<char> {
        let mut tabs = Tabs::of('a');
        for letter in 'b'..=last {
            tabs.open(letter, Beside::Shown);
        }
        tabs
    }

    fn id(tabs: &Tabs<char>, letter: char) -> TabId {
        tabs.iter().find(|tab| tab.holds == letter).unwrap().id
    }

    #[test]
    fn a_new_tab_stands_behind_the_one_that_shows() {
        let mut tabs = to('c');
        assert_eq!(row(&tabs), "ab[c]");
        tabs.show(id(&tabs, 'a'));
        tabs.open('d', Beside::Behind);
        assert_eq!(row(&tabs), "[a]dbc");
        tabs.open('e', Beside::Shown);
        assert_eq!(row(&tabs), "a[e]dbc");
        tabs.turn(-2);
        assert_eq!(row(&tabs), "aedb[c]");
        tabs.turn(1);
        assert_eq!(row(&tabs), "[a]edbc");
    }

    #[test]
    fn a_closed_tab_comes_back_where_it_stood() {
        let mut tabs = to('d');
        tabs.show(id(&tabs, 'b'));
        assert!(tabs.close(id(&tabs, 'b')));
        assert_eq!(row(&tabs), "a[c]d");
        assert!(tabs.close(id(&tabs, 'a')));
        assert_eq!(row(&tabs), "[c]d");
        tabs.reopen();
        tabs.reopen();
        assert_eq!(row(&tabs), "a[b]cd");
        assert!(!tabs.can_reopen());
        assert_eq!(tabs.reopen(), None);
        tabs.show(id(&tabs, 'd'));
        assert!(tabs.close(id(&tabs, 'd')));
        assert_eq!(row(&tabs), "ab[c]");
    }

    #[test]
    fn the_last_tab_stays_for_the_window_to_close() {
        let mut tabs = Tabs::of('a');
        let a = tabs.shown().id;
        assert!(!tabs.close(a));
        assert_eq!(tabs.take_out(a), None);
        assert!(tabs.close(TabId(99)), "a tab that is gone closes no window");
        assert_eq!(row(&tabs), "[a]");
    }

    #[test]
    fn pinned_tabs_stand_first_whatever_is_done() {
        let mut tabs = to('d');
        tabs.pin(id(&tabs, 'c'), true);
        tabs.pin(id(&tabs, 'a'), true);
        assert_eq!(row(&tabs), "c*a*b[d]");
        tabs.move_to(id(&tabs, 'd'), 0);
        assert_eq!(row(&tabs), "c*a*[d]b");
        tabs.move_to(id(&tabs, 'c'), 3);
        assert_eq!(row(&tabs), "a*c*[d]b");
        tabs.show(id(&tabs, 'a'));
        tabs.open('e', Beside::Shown);
        assert_eq!(row(&tabs), "a*c*[e]db");
        tabs.take_in('f', 0);
        assert_eq!(row(&tabs), "a*c*[f]edb");
        tabs.pin(id(&tabs, 'a'), false);
        assert_eq!(row(&tabs), "c*a[f]edb");
        tabs.close(id(&tabs, 'c'));
        tabs.pin(id(&tabs, 'f'), true);
        tabs.reopen();
        assert_eq!(row(&tabs), "[c*]f*aedb");
    }

    #[test]
    fn closing_the_others_leaves_the_pinned_ones() {
        let mut tabs = to('e');
        tabs.pin(id(&tabs, 'b'), true);
        tabs.close_others(id(&tabs, 'd'));
        assert_eq!(row(&tabs), "b*[d]");
        for _ in 0..3 {
            tabs.reopen();
        }
        assert_eq!(tabs.count(), 5);
        assert_eq!(tabs.take_out(id(&tabs, 'd')), Some('d'));
        assert_eq!(tabs.count(), 4);
    }
}
