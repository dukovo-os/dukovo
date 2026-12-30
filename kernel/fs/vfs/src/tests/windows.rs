// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The list of a file's windows, against one that is walked whole.

use std::collections::BTreeMap;
use std::ops::Range;
use std::vec::Vec;

use proptest::prelude::*;

use crate::cache::windows::list::{GROUP, List};
use crate::cache::{FrameOf, Place, Window};
use crate::{KArc, mem};

/// A window that says its number where one says what was used.
struct Numbered(u64);

impl Window for Numbered {
    fn protect(&self, _: Range<u64>, _: FrameOf<'_>) {}

    fn unmap(&self, _: Range<u64>, _: FrameOf<'_>) {}

    fn used(&self, _: Range<u64>, _: FrameOf<'_>) -> u64 {
        self.0
    }
}

/// The windows there are and their places, beside the list.
#[derive(Default)]
struct Kept {
    windows: BTreeMap<u64, (Place, Range<u64>)>,
    made: u64,
}

impl Kept {
    fn add(&mut self, list: &mut List, pages: Range<u64>) {
        let window: KArc<dyn Window> = mem::arc(Numbered(self.made)).unwrap();
        let place = list.add(window, pages.clone()).unwrap();
        assert!(self.windows.values().all(|(other, _)| *other != place));
        self.windows.insert(self.made, (place, pages));
        self.made += 1;
    }

    /// Checks that a walk of `pages` finds each window that shows some of
    /// them once, and the pages that it shows.
    fn check(&self, list: &List, pages: Range<u64>) {
        let mut found = Vec::new();
        list.walk(&pages, |window, shown| {
            found.push((window.used(0..0, &|_| None), shown));
        });
        found.sort_unstable_by_key(|(number, _)| *number);
        let shown = self.windows.iter().map(|(&number, (_, shown))| {
            (number, shown.start.max(pages.start)..shown.end.min(pages.end))
        });
        assert_eq!(found, shown.filter(|(_, both)| !both.is_empty()).collect::<Vec<_>>());
    }
}

#[derive(Clone, Debug)]
enum Op {
    Add(Range<u64>),
    /// Adds so many windows of one page, each two pages after the last.
    AddRun(u64, u64),
    Remove(prop::sample::Index),
    /// Removes every other window.
    Thin,
    Grow(prop::sample::Index, u64),
    Walk(Range<u64>),
}

fn pages() -> impl Strategy<Value = Range<u64>> {
    prop_oneof![
        8 => (0..500u64, 1..20u64).prop_map(|(first, len)| first..first + len),
        1 => (0..500u64).prop_map(|first| first..u64::MAX),
    ]
}

proptest! {
    #[test]
    fn a_walk_finds_the_windows_that_show_its_pages(ops in proptest::collection::vec(prop_oneof![
        4 => pages().prop_map(Op::Add),
        1 => (0..400u64, 1..3 * GROUP as u64).prop_map(|(first, count)| Op::AddRun(first, count)),
        3 => any::<prop::sample::Index>().prop_map(Op::Remove),
        1 => Just(Op::Thin),
        2 => (any::<prop::sample::Index>(), 0..600u64).prop_map(|(at, end)| Op::Grow(at, end)),
        3 => pages().prop_map(Op::Walk),
    ], 0..60)) {
        let mut list = List::new();
        let mut kept = Kept::default();
        for op in ops {
            match op {
                Op::Add(pages) => kept.add(&mut list, pages),
                Op::AddRun(first, count) => {
                    for at in 0..count {
                        kept.add(&mut list, first + 2 * at..first + 2 * at + 1);
                    }
                }
                Op::Remove(at) if !kept.windows.is_empty() => {
                    let number = *at.get(&kept.windows.keys().copied().collect::<Vec<_>>());
                    let (place, _) = kept.windows.remove(&number).unwrap();
                    assert_eq!(list.remove(place).unwrap().used(0..0, &|_| None), number);
                    // A place is taken once.
                    assert!(list.remove(place).is_none());
                    list.grow(place, u64::MAX);
                }
                Op::Thin => {
                    for number in kept.windows.keys().copied().step_by(2).collect::<Vec<_>>() {
                        let (place, _) = kept.windows.remove(&number).unwrap();
                        assert!(list.remove(place).is_some());
                    }
                }
                Op::Grow(at, end) if !kept.windows.is_empty() => {
                    let number = *at.get(&kept.windows.keys().copied().collect::<Vec<_>>());
                    let (place, shown) = kept.windows.get_mut(&number).unwrap();
                    list.grow(*place, end);
                    shown.end = shown.end.max(end);
                }
                Op::Walk(pages) => kept.check(&list, pages),
                Op::Remove(_) | Op::Grow(..) => {}
            }
            list.check();
            prop_assert_eq!(list.is_empty(), kept.windows.is_empty());
        }
        kept.check(&list, 0..u64::MAX);
        kept.check(&list, 100..101);
    }
}
