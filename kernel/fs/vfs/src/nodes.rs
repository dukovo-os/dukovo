// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The nodes a filesystem has in use, looked through when memory runs out.
//!
//! A filesystem on a disk keeps its nodes in use in a table, held weakly
//! and sorted by number. When memory runs out, the thread that drops clean
//! pages goes through the table for the files' ([`shrink`]). The thread
//! that needs the memory may hold any lock of the filesystem, the table's
//! among them, until those pages went: so this does not wait for the
//! table, and takes no memory itself.

use alloc::sync::Weak;

use radix_sync::Mutex;

use crate::mem::{Alloc, KArc, KVec};

/// How many nodes are looked at with the table held once: few enough for
/// the stack.
const BATCH: usize = 32;

/// Has `drop_pages` drop pages of the nodes in `table`, each told how many
/// are still wanted of `max`, until so many went; returns how many did.
/// Ends early when somebody else holds the table.
///
/// The table is not held while pages go, nor while a node does whose last
/// user let go of it meanwhile: that takes it out of the table.
pub fn shrink<K: Copy + Ord, N>(
    table: &Mutex<KVec<(K, Weak<N, Alloc>)>>,
    max: usize,
    drop_pages: impl Fn(&N, usize) -> usize,
) -> usize {
    let mut dropped = 0;
    let mut last = None;
    while dropped < max {
        let mut batch = [const { None::<KArc<N>> }; BATCH];
        let mut held = 0;
        {
            let Some(nodes) = table.try_lock() else { break };
            let from = last.map_or(0, |last| nodes.partition_point(|(key, _)| *key <= last));
            for (key, node) in &nodes[from..] {
                if held == BATCH {
                    break;
                }
                last = Some(*key);
                if let Some(node) = node.upgrade() {
                    batch[held] = Some(node);
                    held += 1;
                }
            }
        }
        if held == 0 {
            break;
        }
        for node in batch.into_iter().flatten() {
            if dropped < max {
                dropped += drop_pages(&node, max - dropped);
            }
        }
    }
    dropped
}

#[cfg(test)]
mod tests {
    use core::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::mem;

    /// A node with pages to drop, in a table it takes itself out of as it
    /// goes, as a filesystem's do.
    struct Node<'t> {
        table: &'t Table<'t>,
        number: u32,
        pages: AtomicUsize,
    }

    type Table<'t> = Mutex<KVec<(u32, Weak<Node<'t>, Alloc>)>>;

    impl Drop for Node<'_> {
        fn drop(&mut self) {
            self.table.lock().retain(|(number, _)| *number != self.number);
        }
    }

    /// `count` nodes of two pages each, in `table`.
    fn fill<'t>(table: &'t Table<'t>, count: u32) -> Vec<KArc<Node<'t>>> {
        let nodes: Vec<_> = (0..count)
            .map(|number| mem::arc(Node { table, number, pages: AtomicUsize::new(2) }).unwrap())
            .collect();
        for node in &nodes {
            mem::push(&mut table.lock(), (node.number, KArc::downgrade(node))).unwrap();
        }
        nodes
    }

    /// Drops up to `most` of a node's pages.
    fn drop_pages(node: &Node<'_>, most: usize) -> usize {
        let went = most.min(node.pages.load(Ordering::Relaxed));
        node.pages.fetch_sub(went, Ordering::Relaxed);
        went
    }

    #[test]
    fn as_many_pages_go_as_are_wanted_or_all_there_are() {
        let table = Mutex::new(mem::vec());
        let nodes = fill(&table, 100);
        assert_eq!(shrink(&table, 151, drop_pages), 151);
        assert_eq!(shrink(&table, 100, drop_pages), 49);
        assert_eq!(shrink(&table, 100, drop_pages), 0);
        assert!(nodes.iter().all(|node| node.pages.load(Ordering::Relaxed) == 0));
    }

    #[test]
    fn a_node_may_go_while_its_pages_do() {
        let table = Mutex::new(mem::vec());
        let nodes = Mutex::new(fill(&table, 100));
        let dropped = shrink(&table, usize::MAX, |node, most| {
            // Its last users let go of it and of the next one.
            nodes.lock().retain(|kept| kept.number > node.number + 1);
            drop_pages(node, most)
        });
        assert!((100..=200).contains(&dropped), "{dropped}");
        assert!(table.lock().is_empty());
    }

    #[test]
    fn a_table_somebody_holds_is_passed_over() {
        let table = Mutex::new(mem::vec());
        let _nodes = fill(&table, 1);
        let held = table.lock();
        assert_eq!(shrink(&table, 1, drop_pages), 0);
        drop(held);
        assert_eq!(shrink(&table, 1, drop_pages), 1);
    }
}
