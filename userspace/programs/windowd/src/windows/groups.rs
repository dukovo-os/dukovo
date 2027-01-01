// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Windows that lie side by side are a group, which the desktop shows as
//! one and brings forward together.
//!
//! The windows of a desktop that lie in zones of which none overlaps
//! another are a group, with a number that is not used again. A window
//! that snaps joins the group of its desktop and takes the place of one
//! whose zone it overlaps. One that is moved out of its zone, maximized,
//! closed or taken to another desktop leaves it; a minimized one stays. A
//! group of one is none. A group is kept with the places of its windows
//! ([`crate::places`], ADR 0848), so that it is there again after a
//! sign-in. Where the person wants no groups (windowd.json(5),
//! `windows.groups`), no window is in one, and none is kept.

use smithay::desktop::Window;

use super::desks::Desk;
use super::zones::{Splits, Zone};
use super::{Framed, Windows};
use crate::shell::Shell;

/// A window in a group.
#[derive(Debug)]
struct Member<W> {
    window: W,
    number: u32,
    /// Whether it was restored into its group and the others of it have
    /// not shown yet: it is a group of one until they do.
    waits: bool,
}

/// A window of the desktop the window that snaps is on.
#[derive(Debug)]
pub struct Neighbor<W> {
    /// The window.
    pub window: W,
    /// The zone it is snapped to.
    pub zone: Zone,
    /// Whether it is off the screens.
    pub minimized: bool,
}

/// The groups of the windows.
#[derive(Debug)]
pub struct Groups<W = Window> {
    members: Vec<Member<W>>,
    /// The largest number that was used.
    last: u32,
    /// The numbers that groups of an earlier sign-in have now: that
    /// number, and the one here.
    restored: Vec<(u32, u32)>,
    /// Whether the person wants none.
    off: bool,
}

impl<W> Default for Groups<W> {
    fn default() -> Groups<W> {
        Groups { members: Vec::new(), last: 0, restored: Vec::new(), off: false }
    }
}

impl<W: Clone + PartialEq> Groups<W> {
    fn member(&self, window: &W) -> Option<&Member<W>> {
        self.members.iter().find(|member| member.window == *window)
    }

    fn count(&self, number: u32) -> usize {
        self.members.iter().filter(|member| member.number == number).count()
    }

    /// The number of the group `window` is in, 0 for none.
    fn number(&self, window: &W) -> u32 {
        let number = self.member(window).map_or(0, |member| member.number);
        if self.count(number) > 1 { number } else { 0 }
    }

    /// The number that is kept of `window`, which a group of one that
    /// waits for its others has too.
    fn kept(&self, window: &W) -> u32 {
        self.member(window).map_or(0, |member| member.number)
    }

    fn next(&mut self) -> u32 {
        self.last = self.last.saturating_add(1);
        self.last
    }

    /// `window` is in the place of `old` from now on: they are tabs of one
    /// frame.
    pub(super) fn stands_for(&mut self, window: &W, old: &W) {
        self.forget(window);
        if let Some(member) = self.members.iter_mut().find(|member| member.window == *old) {
            member.window = window.clone();
        }
    }

    /// `window` came back into a frame with others, which one of them has a
    /// group for: that goes on waiting if there is none but that frame.
    pub(super) fn shares_frame(&mut self, window: &W) {
        let number = self.kept(window);
        self.forget(window);
        if self.count(number) == 1 {
            let left = self.members.iter_mut().filter(|left| left.number == number);
            left.for_each(|left| left.waits = true);
        }
    }

    /// `window` is in no group.
    pub(super) fn forget(&mut self, window: &W) {
        self.members.retain(|member| member.window != *window);
    }

    fn put(&mut self, window: W, number: u32, waits: bool) {
        self.members.retain(|member| member.window != window);
        self.members.push(Member { window, number, waits });
    }

    /// Drops the groups that are of one window and wait for none.
    fn drop_single(&mut self) {
        let single: Vec<u32> = self
            .members
            .iter()
            .filter(|member| !member.waits && self.count(member.number) < 2)
            .map(|member| member.number)
            .collect();
        self.members.retain(|member| !single.contains(&member.number));
    }

    /// There are groups from now on, or not if `off`: those there are, are
    /// none any more. Returns whether that is a change.
    fn turn(&mut self, off: bool) -> bool {
        if off {
            self.members.clear();
            self.restored.clear();
        }
        core::mem::replace(&mut self.off, off) != off
    }

    /// `window` snapped to `zone` of a desktop whose splits are `splits`
    /// and whose other snapped windows are `neighbors`, the last used
    /// first. It joins their group, taking the place of those whose zones
    /// it overlaps; with no group there, it makes one with those beside
    /// it that show.
    fn enter(&mut self, window: W, zone: Zone, splits: Splits, neighbors: &[Neighbor<W>]) {
        if self.off {
            return;
        }
        self.members.retain(|member| member.window != window);
        let group = neighbors.iter().map(|other| self.number(&other.window)).find(|n| *n > 0);
        if let Some(number) = group {
            let replaced: Vec<&W> = neighbors
                .iter()
                .filter(|other| splits.overlaps(other.zone, zone))
                .map(|other| &other.window)
                .collect();
            self.members
                .retain(|member| member.number != number || !replaced.contains(&&member.window));
            self.put(window, number, false);
        } else {
            self.begin(window, zone, splits, neighbors);
        }
        self.drop_single();
    }

    /// Makes a group of `window` and those of `neighbors` that show and
    /// overlap neither it nor one another.
    fn begin(&mut self, window: W, zone: Zone, splits: Splits, neighbors: &[Neighbor<W>]) {
        let mut taken = vec![zone];
        let mut beside = Vec::new();
        for other in neighbors.iter().filter(|other| !other.minimized) {
            if taken.iter().all(|taken| !splits.overlaps(*taken, other.zone)) {
                taken.push(other.zone);
                beside.push(other.window.clone());
            }
        }
        if beside.is_empty() {
            return;
        }
        let number = self.next();
        for other in beside {
            self.put(other, number, false);
        }
        self.put(window, number, false);
    }

    /// Lets go of the windows that are on no desktop's zone any more, as
    /// `lies` says of each, and of those on another desktop than the most
    /// of their group. A group of which as many are on one desktop as on
    /// another is none.
    fn retain<D: PartialEq>(&mut self, lies: impl Fn(&W) -> Option<D>) {
        self.members.retain(|member| lies(&member.window).is_some());
        let places: Vec<(u32, D)> = self
            .members
            .iter()
            .filter_map(|member| Some((member.number, lies(&member.window)?)))
            .collect();
        let with = |number: u32, desk: &D| {
            places.iter().filter(|(other, at)| *other == number && at == desk).count()
        };
        self.members.retain(|member| {
            let Some(desk) = lies(&member.window) else { return false };
            let own = with(member.number, &desk);
            let fewer = |(number, at): &(u32, D)| {
                *number != member.number || *at == desk || with(*number, at) < own
            };
            places.iter().all(fewer)
        });
        self.drop_single();
    }

    /// `window` shows again, and was in the group `saved` of an earlier
    /// sign-in.
    fn restore(&mut self, window: W, saved: u32) {
        if saved == 0 || self.off {
            return;
        }
        let known = self.restored.iter().find(|(old, _)| *old == saved).map(|(_, new)| *new);
        let number = known.unwrap_or_else(|| {
            let number = self.next();
            self.restored.push((saved, number));
            number
        });
        let first = self.count(number) == 0;
        self.put(window, number, first);
        if !first {
            self.members
                .iter_mut()
                .filter(|member| member.number == number)
                .for_each(|member| member.waits = false);
        }
    }
}

impl Windows {
    /// The number of the group of windows `window` is in, 0 for none.
    pub fn group_of(&self, window: &Window) -> u32 {
        self.groups.number(window)
    }

    /// The number of `window`'s group as it is kept with its place.
    pub(super) fn kept_group(&self, window: &Window) -> u32 {
        self.groups.kept(window)
    }

    /// Groups made from now on have numbers above `used`.
    pub fn number_groups_after(&mut self, used: u32) {
        self.groups.last = self.groups.last.max(used);
    }

    /// Whether windows that are snapped side by side are a group is `on`
    /// from now on. Those that lie so already become one with the next that
    /// snaps beside them. Returns whether that is a change.
    pub fn group_snapped(&mut self, on: bool) -> bool {
        self.groups.turn(!on)
    }

    /// The window at `index` was snapped by the person.
    pub(super) fn enter_group(&mut self, index: usize) {
        self.prune_groups();
        let framed = &self.framed[index];
        let Some(zone) = framed.zone else { return };
        let (screen, desk, window) = (framed.screen.clone(), framed.desk, framed.window.clone());
        let neighbors: Vec<Neighbor<Window>> = self
            .by_use()
            .into_iter()
            .filter(|other| other.screen == screen && other.desk == desk)
            .filter(|other| !other.behind && other.window != window)
            .filter_map(|other| {
                let (window, minimized) = (other.window.clone(), other.minimized);
                Some(Neighbor { window, zone: other.zone?, minimized })
            })
            .collect();
        let splits = self.splits_of(&screen, desk);
        self.groups.enter(window, zone, splits, &neighbors);
    }

    /// The window at `index` shows again where it was, in the group
    /// `saved`.
    pub(super) fn restore_group(&mut self, index: usize, saved: u32) {
        self.groups.restore(self.framed[index].window.clone(), saved);
    }

    /// Lets the windows that were moved out of their zones, maximized,
    /// closed or taken elsewhere leave their groups.
    pub fn prune_groups(&mut self) {
        let framed = &self.framed;
        self.groups.retain(|window| {
            let framed = framed.iter().find(|framed| framed.window == *window)?;
            framed.zone?;
            // A window that is away from a screen that went is still of
            // its desktop there.
            Some(match &framed.home {
                Some(home) => (home.screen.clone(), home.desk),
                None => (framed.screen.clone(), framed.desk),
            })
        });
    }

    /// The windows of the group `group`, the one used longest ago first.
    fn group_members(&self, group: u32) -> Vec<&Framed> {
        let mut members = self.by_use();
        members.retain(|framed| group > 0 && self.groups.number(&framed.window) == group);
        members.reverse();
        members
    }
}

impl Shell {
    /// Shows all windows of the group `group`, minimized ones too, over
    /// the others in the order they were last used, and gives the last
    /// used the keyboard.
    pub fn show_group(&mut self, group: u32) {
        let members = self.windows.group_members(group);
        let Some(last) = members.last() else { return };
        let (screen, desk) = (last.screen.clone(), last.desk);
        let members: Vec<Window> = members.iter().map(|framed| framed.window.clone()).collect();
        if self.windows.desks().row(&screen).shown() != desk {
            self.change_desks(&screen, Desk::Show(desk), None);
        }
        for window in &members {
            self.windows.unminimize(window);
            self.windows.raise_family(window);
        }
        let last = members.last();
        self.focus(last);
        self.changed.windows = true;
    }
}

#[cfg(test)]
mod tests {
    use super::super::zones::{Level, Side};
    use super::*;

    const LEFT: Zone = Zone::Half(Side::Left);
    const RIGHT: Zone = Zone::Half(Side::Right);
    const UPPER: Zone = Zone::Quarter(Side::Right, Level::Upper);
    const LOWER: Zone = Zone::Quarter(Side::Right, Level::Lower);

    fn beside(window: u8, zone: Zone) -> Neighbor<u8> {
        Neighbor { window, zone, minimized: false }
    }

    fn enter(groups: &mut Groups<u8>, window: u8, zone: Zone, others: &[Neighbor<u8>]) {
        groups.enter(window, zone, Splits::default(), others);
    }

    fn numbers(groups: &Groups<u8>) -> [u32; 4] {
        core::array::from_fn(|window| groups.number(&(window as u8 + 1)))
    }

    #[test]
    fn a_window_alone_is_in_no_group_and_two_side_by_side_are() {
        let mut groups = Groups::default();
        enter(&mut groups, 1, LEFT, &[]);
        assert_eq!(numbers(&groups), [0; 4]);
        enter(&mut groups, 2, RIGHT, &[beside(1, LEFT)]);
        assert_eq!(numbers(&groups), [1, 1, 0, 0]);
    }

    #[test]
    fn a_window_takes_the_place_of_one_it_overlaps() {
        let mut groups = Groups::default();
        enter(&mut groups, 2, RIGHT, &[beside(1, LEFT)]);
        enter(&mut groups, 3, UPPER, &[beside(2, RIGHT), beside(1, LEFT)]);
        assert_eq!(numbers(&groups), [1, 0, 1, 0]);
        enter(&mut groups, 4, LOWER, &[beside(3, UPPER), beside(1, LEFT)]);
        assert_eq!(numbers(&groups), [1, 0, 1, 1]);
    }

    #[test]
    fn a_group_left_with_one_window_is_none_and_its_number_is_not_used_again() {
        let mut groups = Groups::default();
        enter(&mut groups, 2, RIGHT, &[beside(1, LEFT)]);
        groups.retain(|window| (*window != 2).then_some(0));
        assert_eq!(numbers(&groups), [0; 4]);
        enter(&mut groups, 3, RIGHT, &[beside(1, LEFT)]);
        assert_eq!(numbers(&groups), [2, 0, 2, 0]);
    }

    #[test]
    fn a_window_on_another_desktop_than_its_group_leaves_it() {
        let mut groups = Groups::default();
        enter(&mut groups, 2, RIGHT, &[beside(1, LEFT)]);
        enter(&mut groups, 3, LOWER, &[beside(2, RIGHT), beside(1, LEFT)]);
        enter(&mut groups, 4, UPPER, &[beside(3, LOWER), beside(1, LEFT)]);
        groups.retain(|window| Some(u8::from(*window == 3)));
        assert_eq!(numbers(&groups), [1, 0, 0, 1]);
    }

    #[test]
    fn a_minimized_window_stays_in_its_group_and_begins_none() {
        let mut groups = Groups::default();
        let away = Neighbor { minimized: true, ..beside(1, LEFT) };
        enter(&mut groups, 2, RIGHT, &[away]);
        assert_eq!(numbers(&groups), [0; 4]);
    }

    #[test]
    fn turned_off_there_is_no_group_and_on_again_the_next_snap_makes_one() {
        let mut groups = Groups::default();
        enter(&mut groups, 2, RIGHT, &[beside(1, LEFT)]);
        groups.restore(3, 9);
        assert!(groups.turn(true) && !groups.turn(true));
        assert_eq!((numbers(&groups), groups.kept(&3)), ([0; 4], 0));
        enter(&mut groups, 2, RIGHT, &[beside(1, LEFT)]);
        groups.restore(3, 9);
        assert_eq!((numbers(&groups), groups.kept(&3)), ([0; 4], 0));
        assert!(groups.turn(false));
        assert_eq!(numbers(&groups), [0; 4]);
        enter(&mut groups, 2, RIGHT, &[beside(1, LEFT)]);
        assert_eq!(numbers(&groups), [3, 3, 0, 0]);
    }

    #[test]
    fn windows_of_one_saved_group_are_a_group_again_with_a_new_number() {
        let mut groups = Groups { last: 7, ..Groups::default() };
        groups.restore(1, 3);
        assert_eq!((groups.number(&1), groups.kept(&1)), (0, 8));
        groups.retain(|_| Some(0));
        assert_eq!(groups.kept(&1), 8);
        groups.restore(2, 3);
        groups.restore(3, 0);
        assert_eq!(numbers(&groups), [8, 8, 0, 0]);
    }
}
