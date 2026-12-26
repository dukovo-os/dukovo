// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The nodes a filesystem has in use, gone through when memory runs out.
//!
//! A filesystem on a disk keeps its nodes in use in a table, held weakly
//! and sorted by number. When memory runs out, the reclaim thread goes
//! through the tables for the clean pages of the nodes' files ([`shrink`]),
//! and the thread that needs the memory waits for it, whatever it holds:
//! a table that somebody holds is passed over, as every cache is
//! ([`Wanted`]), and the walk takes no memory itself.
//!
//! FAT, exFAT and NTFS hold their table while they read a node that is not
//! in it. One that waits for memory meanwhile keeps the pages of the files
//! on its own disk.
//!
//! What a pass found stands in the log when a domain is stopped for want
//! of memory ("Out of memory: the last pass through the files' pages").
//! The boot test `atlas-small` runs a small machine out of free memory
//! while a folder of 100,000 files is read.

use alloc::sync::Weak;

use radix_sync::Mutex;

use crate::Wanted;
use crate::mem::{Alloc, KArc, KVec};

/// How many nodes are taken from the table at once, on the stack.
const BATCH: usize = 32;

/// Has `drop_pages` drop pages of the nodes in `table`, one after another,
/// until as many went as are `wanted`.
///
/// The table is not held while pages go, nor when a node does: one whose
/// last user let go of it meanwhile ends here, with what its filesystem does
/// then. A removed file's space on the disk may be freed so, which waits for
/// locks as any other end of a node does.
pub fn shrink<K: Copy + Ord, N>(
    table: &Mutex<KVec<(K, Weak<N, Alloc>)>>,
    wanted: &mut Wanted,
    drop_pages: impl Fn(&N, &mut Wanted),
) {
    let mut last = None;
    loop {
        let mut batch = [const { None::<KArc<N>> }; BATCH];
        let mut taken = 0;
        {
            let Some(nodes) = wanted.hold(table) else { return };
            let from = last.map_or(0, |last| nodes.partition_point(|(key, _)| *key <= last));
            for (key, node) in &nodes[from..] {
                if taken == BATCH {
                    break;
                }
                last = Some(*key);
                // The entry of a node that ended stays until the table is
                // full.
                if let Some(node) = node.upgrade() {
                    batch[taken] = Some(node);
                    taken += 1;
                }
            }
        }
        if taken == 0 {
            return;
        }
        for node in batch.into_iter().flatten() {
            drop_pages(&node, wanted);
        }
    }
}

#[cfg(test)]
mod tests {
    use core::cell::{Cell, RefCell};

    use super::*;
    use crate::mem;

    /// A node with pages to drop.
    struct Node {
        number: u32,
        pages: Cell<usize>,
    }

    type Table = Mutex<KVec<(u32, Weak<Node, Alloc>)>>;

    /// `count` nodes of two pages each, and the table that has them.
    fn filled(count: u32) -> (Table, Vec<KArc<Node>>) {
        let nodes: Vec<_> = (0..count)
            .map(|number| mem::arc(Node { number, pages: Cell::new(2) }).unwrap())
            .collect();
        let mut table = mem::vec();
        for node in &nodes {
            mem::push(&mut table, (node.number, KArc::downgrade(node))).unwrap();
        }
        (Mutex::new(table), nodes)
    }

    fn drop_pages(node: &Node, wanted: &mut Wanted) {
        let went = wanted.left().min(node.pages.get());
        node.pages.set(node.pages.get() - went);
        wanted.count(went);
    }

    /// How many pages of the nodes in `table` go when `pages` are wanted.
    fn dropped(table: &Table, pages: usize) -> usize {
        let mut wanted = Wanted::new(pages);
        shrink(table, &mut wanted, drop_pages);
        assert!(!wanted.passed_over());
        wanted.dropped()
    }

    #[test]
    fn as_many_pages_go_as_are_wanted_or_all_there_are() {
        let (table, _nodes) = filled(100);
        assert_eq!(dropped(&table, 151), 151);
        assert_eq!(dropped(&table, 100), 49);
        assert_eq!(dropped(&table, 100), 0);
    }

    #[test]
    fn entries_of_nodes_that_ended_are_stepped_over() {
        let (table, mut nodes) = filled(200);
        nodes.retain(|node| node.number % 50 == 49);
        assert_eq!(table.lock().len(), 200);
        assert_eq!(dropped(&table, usize::MAX), 8);
    }

    #[test]
    fn a_table_that_changes_between_batches_misses_no_node_that_stays() {
        let (table, nodes) = filled(100);
        let users = RefCell::new(nodes);
        let mut wanted = Wanted::new(usize::MAX);
        shrink(&table, &mut wanted, |node, wanted| {
            if node.number == 0 {
                // The first ten end, and their entries go.
                users.borrow_mut().drain(..10);
                table.lock().retain(|(number, _)| *number >= 10);
            }
            drop_pages(node, wanted);
        });
        assert_eq!(wanted.dropped(), 200, "the first batch still had the ten");
        assert!(users.borrow().iter().all(|node| node.pages.get() == 0));
    }

    #[test]
    fn a_table_somebody_holds_is_passed_over() {
        let (table, _nodes) = filled(1);
        let held = table.lock();
        let mut wanted = Wanted::new(1);
        shrink(&table, &mut wanted, drop_pages);
        assert_eq!((wanted.dropped(), wanted.passed_over()), (0, true));
        drop(held);
        assert_eq!(dropped(&table, 1), 1);
    }
}
