// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Moving anonymous memory to other NUMA nodes (ADR 0942): the walk that
//! follows a change of a resource domain's memory nodes.
//!
//! A walk goes through an address space's pages in order, a [`batch`] at
//! a time, with the space's mappings kept from changing for the batch
//! (the kernel holds its regions locked) and let go between batches, so
//! that a large space neither keeps its faults waiting nor holds a CPU
//! for long. A batch looks at up to [`BATCH`] pages that map a frame. A
//! page of anonymous memory on a node outside the set moves: a frame is
//! taken on the nearest node of the set ([`NodePolicy::Within`]), and
//! [`Pages::move_page`] copies the page to it once no CPU can reach the
//! old one and maps the new one in its place. A page that the space maps
//! in a shared mapping, that another space maps too, or that a device has
//! pinned, stays and is counted ([`Moves::unmoved`]): with no record of
//! the other spaces that map a frame, only the one space that maps it can
//! be changed. Once the set's nodes have no frame free above their
//! reserves, the walk only counts: it never reclaims memory or stops a
//! domain to make room.
//!
//! [`NodePolicy::Within`]: crate::NodePolicy::Within

use crate::context::Flags;
use crate::frames::Frames;
use crate::page::{Owner, PAGE_SIZE};

/// The most pages that map a frame one [`batch`] looks at.
pub const BATCH: usize = 512;

/// The most pages to move that one look at the page tables gathers: the
/// list lives on the stack, and the tables stay locked while it fills.
const GATHER: usize = 32;

/// What a walk needs of an address space whose mappings stay as they are
/// meanwhile: the kernel's spaces, with their regions locked, and a
/// stand-in in the tests.
pub trait Pages {
    /// Calls `each` with every page from `start` to `end` that maps a
    /// frame of its own (with access or without), in order, while it
    /// returns `true`: its address, its frame, and whether the space alone
    /// decides what it maps there (private memory, not a shared
    /// mapping's). The page tables are locked meanwhile, so `each` must
    /// not sleep, allocate or take a lock.
    fn scan(&self, start: u64, end: u64, each: &mut dyn FnMut(u64, u64, bool) -> bool);

    /// Moves the page at `virt` from frame `from` to frame `to`: once no
    /// CPU can reach `from`, copies it to `to` and maps `to` with the
    /// access the page had. `false`, with nothing changed for good, if the
    /// page no longer maps `from`.
    fn move_page(&self, virt: u64, from: u64, to: u64) -> bool;
}

/// What walks have done.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Moves {
    /// Pages moved to a node of the set.
    pub moved: u64,
    /// Pages found on a node outside the set that stayed.
    pub unmoved: u64,
}

/// Where the walk of one space is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Walk {
    /// The address the next batch starts at.
    pub at: u64,
    /// Whether the set's nodes had a frame free when last asked: once
    /// they had none, the walk only counts.
    pub room: bool,
}

impl Walk {
    /// A walk from `start`.
    pub const fn from(start: u64) -> Walk {
        Walk { at: start, room: true }
    }
}

/// Looks at up to [`BATCH`] pages from `walk.at` to `end` that map a
/// frame, and moves those of anonymous memory outside `nodes` (a bit each)
/// to a node of `nodes`, counting in `moves` what moved and what stayed.
/// Returns whether the walk has reached `end`; if not, `walk.at` is where
/// the next batch starts.
pub fn batch(
    frames: &Frames,
    pages: &dyn Pages,
    walk: &mut Walk,
    end: u64,
    nodes: u8,
    moves: &mut Moves,
) -> bool {
    let mut left = BATCH;
    while left > 0 && walk.at < end {
        let mut found = [(0u64, 0u64); GATHER];
        let (mut n, mut next) = (0, end);
        let mut seen = 0;
        pages.scan(walk.at, end, &mut |virt, phys, private| {
            seen += 1;
            match frames.info(phys) {
                Some(info)
                    if info.owner() == Owner::Anon
                        && frames.node_of(phys).is_some_and(|node| nodes & (1 << node) == 0) =>
                {
                    if private && info.share_count() == 1 && info.pins() == 0 {
                        found[n] = (virt, phys);
                        n += 1;
                    } else {
                        moves.unmoved += 1;
                    }
                }
                // Memory other than anonymous memory is not the space's
                // to move, and memory on the nodes stays where it is.
                _ => {}
            }
            if n == GATHER || seen == left {
                next = virt + PAGE_SIZE as u64;
                return false;
            }
            true
        });
        for &(virt, phys) in &found[..n] {
            move_one(frames, pages, walk, virt, phys, nodes, moves);
        }
        left -= seen;
        walk.at = next;
    }
    walk.at >= end
}

/// Moves the page at `virt` from frame `phys` to a node of `nodes`, if
/// they have room.
fn move_one(
    frames: &Frames,
    pages: &dyn Pages,
    walk: &mut Walk,
    virt: u64,
    phys: u64,
    nodes: u8,
    moves: &mut Moves,
) {
    let to = walk.room.then(|| {
        frames.alloc_unreclaimed(Flags::MAY_SLEEP.within_nodes(nodes), Owner::Anon, false)
    });
    let Some(Ok(to)) = to else {
        walk.room = false;
        moves.unmoved += 1;
        return;
    };
    // One space maps the new frame, as it did the old one.
    if let Some(info) = frames.info(to) {
        info.set_share_count(1);
    }
    if !pages.move_page(virt, phys, to) {
        let _ = frames.free(to, 0, Owner::Anon);
        moves.unmoved += 1;
        return;
    }
    // The space has let go of the old frame; a pin taken since would hold
    // it still.
    if frames.info(phys).is_some_and(|info| info.unshare() == 0) {
        let _ = frames.free(phys, 0, Owner::Anon);
    }
    moves.moved += 1;
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::collections::BTreeMap;

    use super::*;
    use crate::page::{PAGE_SHIFT, Region};
    use crate::tests::{HostPlatform, records};

    const PAGE: u64 = PAGE_SIZE as u64;

    /// Two nodes of `pages` frames each above 4 GiB; CPU 0 is on node 0.
    fn two_nodes(pages: usize) -> &'static Frames {
        let frames: &'static Frames = Box::leak(Box::new(Frames::new()));
        frames.set_platform(HostPlatform::leak(2, 0));
        frames.set_topology(2, |a, b| if a == b { 10 } else { 20 });
        for node in 0..2u64 {
            let base = (1 << 20) + node * (1 << 16);
            frames.add_region(node as usize, Region { base, pages: records(pages) }).unwrap();
            frames.release(base << PAGE_SHIFT, (base + pages as u64) << PAGE_SHIFT);
        }
        frames.start();
        frames
    }

    /// A space: each page's frame and whether it is private, and how many
    /// times its tables were scanned.
    struct Space {
        map: RefCell<BTreeMap<u64, (u64, bool)>>,
        scans: Cell<usize>,
        /// A page whose entry changes under the walk.
        changes: Option<u64>,
    }

    impl Space {
        fn new() -> Space {
            Space { map: RefCell::new(BTreeMap::new()), scans: Cell::new(0), changes: None }
        }

        /// Maps a new page of anonymous memory from `node` at `virt`.
        fn touch(&self, frames: &Frames, virt: u64, node: u8, private: bool) -> u64 {
            let phys = frames.alloc(0, Flags::MAY_SLEEP.only_node(node), Owner::Anon).unwrap();
            frames.info(phys).unwrap().set_share_count(1);
            self.map.borrow_mut().insert(virt, (phys, private));
            phys
        }

        fn nodes(&self, frames: &Frames) -> Vec<usize> {
            self.map.borrow().values().map(|&(phys, _)| frames.node_of(phys).unwrap()).collect()
        }
    }

    impl Pages for Space {
        fn scan(&self, start: u64, end: u64, each: &mut dyn FnMut(u64, u64, bool) -> bool) {
            self.scans.set(self.scans.get() + 1);
            for (&virt, &(phys, private)) in self.map.borrow().range(start..end) {
                if !each(virt, phys, private) {
                    break;
                }
            }
        }

        fn move_page(&self, virt: u64, from: u64, to: u64) -> bool {
            let mut map = self.map.borrow_mut();
            match map.get_mut(&virt) {
                Some(entry) if entry.0 == from && self.changes != Some(virt) => {
                    entry.0 = to;
                    true
                }
                _ => false,
            }
        }
    }

    /// Walks all of `space` to `nodes`, a batch at a time: how many
    /// batches it took.
    fn walk(frames: &Frames, space: &Space, nodes: u8, moves: &mut Moves) -> usize {
        let mut walk = Walk::from(0);
        let mut batches = 1;
        while !batch(frames, space, &mut walk, u64::MAX, nodes, moves) {
            batches += 1;
        }
        batches
    }

    #[test]
    fn pages_outside_the_nodes_move_and_the_others_stay() {
        let frames = two_nodes(4096);
        let space = Space::new();
        for page in 0..300 {
            space.touch(frames, page * PAGE, (page % 3 == 0) as u8, true);
        }
        let (managed, free0) = frames.node_pages(0);
        let mut moves = Moves::default();
        assert_eq!(walk(frames, &space, 0b10, &mut moves), 1);
        assert_eq!(moves, Moves { moved: 200, unmoved: 0 });
        assert!(space.nodes(frames).iter().all(|&node| node == 1));
        // The old frames went back to node 0.
        assert_eq!(frames.node_pages(0), (managed, free0 + 200));
        assert_eq!(frames.owner_pages(Owner::Anon), 300);
        frames.check().unwrap();
    }

    #[test]
    fn a_batch_looks_at_no_more_than_its_share() {
        let frames = two_nodes(4096);
        let space = Space::new();
        for page in 0..(2 * BATCH as u64 + 10) {
            space.touch(frames, page * PAGE, 0, true);
        }
        let mut walk = Walk::from(0);
        let mut moves = Moves::default();
        assert!(!batch(frames, &space, &mut walk, u64::MAX, 0b10, &mut moves));
        assert_eq!(moves.moved, BATCH as u64);
        assert_eq!(walk.at, BATCH as u64 * PAGE);
        // Each look gathers a handful, so the tables are never locked for
        // a whole batch.
        assert_eq!(space.scans.get(), BATCH / GATHER);
        assert!(!batch(frames, &space, &mut walk, u64::MAX, 0b10, &mut moves));
        assert!(batch(frames, &space, &mut walk, u64::MAX, 0b10, &mut moves));
        assert_eq!(moves, Moves { moved: 2 * BATCH as u64 + 10, unmoved: 0 });
        assert!(space.nodes(frames).iter().all(|&node| node == 1));
    }

    #[test]
    fn pages_on_the_nodes_count_toward_a_batch_without_moving() {
        let frames = two_nodes(4096);
        let space = Space::new();
        for page in 0..=(BATCH as u64) {
            space.touch(frames, page * PAGE, 1, true);
        }
        let mut moves = Moves::default();
        assert_eq!(walk(frames, &space, 0b10, &mut moves), 2);
        assert_eq!(moves, Moves::default());
    }

    #[test]
    fn shared_pinned_and_changed_pages_stay_and_are_counted() {
        let frames = two_nodes(4096);
        let mut space = Space::new();
        let shared = space.touch(frames, 0, 0, true);
        frames.info(shared).unwrap().share();
        let pinned = space.touch(frames, PAGE, 0, true);
        assert!(frames.info(pinned).unwrap().pin());
        space.touch(frames, 2 * PAGE, 0, false);
        space.touch(frames, 3 * PAGE, 0, true);
        space.touch(frames, 4 * PAGE, 0, true);
        space.changes = Some(3 * PAGE);
        let anon = frames.owner_pages(Owner::Anon);
        let mut moves = Moves::default();
        walk(frames, &space, 0b10, &mut moves);
        assert_eq!(moves, Moves { moved: 1, unmoved: 4 });
        assert_eq!(space.nodes(frames), [0, 0, 0, 0, 1]);
        // The frame taken for the page that changed went back.
        assert_eq!(frames.owner_pages(Owner::Anon), anon);
    }

    #[test]
    fn a_walk_whose_nodes_are_full_only_counts() {
        let frames = two_nodes(256);
        // Node 1 full but for its reserve.
        let taken: Vec<u64> = core::iter::from_fn(|| {
            frames.alloc_unreclaimed(Flags::MAY_SLEEP.only_node(1), Owner::Kernel, false).ok()
        })
        .collect();
        let space = Space::new();
        for page in 0..40 {
            space.touch(frames, page * PAGE, 0, true);
        }
        let mut moves = Moves::default();
        walk(frames, &space, 0b10, &mut moves);
        assert_eq!(moves, Moves { moved: 0, unmoved: 40 });
        let failures = frames.failures();
        // Room again: the next walk moves them all.
        for phys in taken {
            frames.free(phys, 0, Owner::Kernel).unwrap();
        }
        let mut moves = Moves::default();
        walk(frames, &space, 0b10, &mut moves);
        assert_eq!(moves, Moves { moved: 40, unmoved: 0 });
        assert_eq!(frames.failures(), failures);
    }
}
