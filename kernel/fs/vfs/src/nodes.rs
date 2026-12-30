// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The nodes a filesystem has in use, so that a file has one node however
//! often it is looked up.
//!
//! A filesystem on a disk keeps them in a table ([`Nodes`]), held weakly and
//! sorted by number. The memory of a node that ended is given back only with
//! its entry, so the table forgets those: before it holds twice as many
//! entries as nodes were in use when it last looked, once a sync has let go
//! of many nodes, and when memory runs out.
//!
//! When memory runs out, the reclaim thread also goes through the tables for
//! the clean pages of the nodes' files ([`Nodes::shrink`]), and the thread
//! that needs the memory waits for it, whatever it holds: a table that
//! somebody holds is passed over, as every cache is ([`Wanted`]), and the
//! walk takes no memory itself.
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

use radix_sync::{Mutex, MutexGuard, Once};

use crate::mem::{self, Alloc, KArc, KVec};
use crate::{Result, Wanted};

/// How many nodes are taken from the table at once, on the stack.
const BATCH: usize = 32;

/// How many entries a table may hold before those of nodes that ended are
/// looked for, however few are in use.
const FEW: usize = 128;

/// Whether anyone but the caller holds the node that `me` leads to. A sync
/// asks it of a file whose last name is gone, which it holds itself: while
/// a program has the file open or mapped, its changed pages are written
/// back as any file's are, so that they can be dropped when memory is
/// short; without one, they go with it unwritten.
pub fn in_use<N>(me: &Once<Weak<N, Alloc>>) -> bool {
    me.get().is_some_and(|me| me.strong_count() > 1)
}

/// The nodes in use, by the number `K` that a file has on its filesystem.
pub struct Nodes<K, N>(Mutex<Table<K, N>>);

/// The table of [`Nodes`], while it is held.
pub struct Table<K, N> {
    /// Sorted by number. An entry stays when its node ends.
    entries: KVec<(K, Weak<N, Alloc>)>,
    /// How many entries there may be before the nodes that ended are
    /// forgotten.
    full: usize,
}

impl<K: Copy + Ord, N> Table<K, N> {
    fn place(&self, key: K) -> core::result::Result<usize, usize> {
        self.entries.binary_search_by_key(&key, |(other, _)| *other)
    }

    /// The node numbered `key`, if it is in use.
    pub fn find(&self, key: K) -> Option<KArc<N>> {
        self.entries[self.place(key).ok()?].1.upgrade()
    }

    /// Puts `node` in under the number `key`, in place of what had it.
    ///
    /// # Errors
    ///
    /// [`Error::NoMemory`](crate::Error::NoMemory).
    pub fn put(&mut self, key: K, node: &KArc<N>) -> Result<()> {
        let node = KArc::downgrade(node);
        if let Ok(at) = self.place(key) {
            self.entries[at].1 = node;
            return Ok(());
        }
        if self.entries.len() >= self.full {
            self.forget_ended();
        }
        let (Ok(at) | Err(at)) = self.place(key);
        Ok(mem::insert(&mut self.entries, at, (key, node))?)
    }

    /// Takes the node numbered `key` out; gives it if it is in use.
    pub fn take(&mut self, key: K) -> Option<KArc<N>> {
        let at = self.place(key).ok()?;
        self.entries.remove(at).1.upgrade()
    }

    /// Whether a node in use has a number that `is_meant`.
    pub fn any(&self, is_meant: impl Fn(K) -> bool) -> bool {
        self.entries.iter().any(|(key, node)| is_meant(*key) && node.strong_count() > 0)
    }

    /// Forgets the nodes that ended.
    fn forget_ended(&mut self) {
        self.entries.retain(|(_, node)| node.strong_count() > 0);
        self.full = (2 * self.entries.len()).max(FEW);
    }

    /// Moves the entries to a smaller table if this one was much larger.
    /// Without the memory for one they stay.
    fn give_back_room(&mut self) {
        if self.entries.capacity() / 4 <= self.full {
            return;
        }
        let Ok(smaller) = mem::vec_with_capacity(self.full) else { return };
        for entry in core::mem::replace(&mut self.entries, smaller) {
            let _ = self.entries.push_within_capacity(entry);
        }
    }
}

impl<K: Copy + Ord, N> Nodes<K, N> {
    /// None yet, and no memory until the first.
    #[must_use]
    pub fn new() -> Nodes<K, N> {
        Nodes(Mutex::new(Table { entries: mem::vec(), full: FEW }))
    }

    /// Holds the table.
    pub fn lock(&self) -> MutexGuard<'_, Table<K, N>> {
        self.0.lock()
    }

    /// The node numbered `key`, if it is in use.
    pub fn find(&self, key: K) -> Option<KArc<N>> {
        self.lock().find(key)
    }

    /// Forgets the nodes that ended after a sync let go of `count` nodes, if
    /// those may be many of the table's. What was written or made since the
    /// last sync was all in use until this one.
    pub fn let_go(&self, count: usize) {
        let mut table = self.lock();
        if count >= FEW.max(table.entries.len() / 4) {
            table.forget_ended();
            table.give_back_room();
        }
    }

    /// Forgets the nodes that ended, for the memory they still take. They
    /// count for none of the pages `wanted`: a page comes free only where
    /// nothing else in it is in use.
    pub fn forget_ended(&self, wanted: &mut Wanted) {
        if let Some(mut table) = wanted.hold(&self.0) {
            table.forget_ended();
        }
    }

    /// Has `drop_pages` drop pages of the nodes, one after another, until as
    /// many went as are `wanted`.
    ///
    /// The table is not held while pages go, nor when a node does: one whose
    /// last user let go of it meanwhile ends here, with what its filesystem
    /// does then. A removed file's space on the disk may be freed so, which
    /// waits for locks as any other end of a node does.
    pub fn shrink(&self, wanted: &mut Wanted, drop_pages: impl Fn(&N, &mut Wanted)) {
        let mut last = None;
        loop {
            let mut batch = [const { None::<KArc<N>> }; BATCH];
            let mut taken = 0;
            {
                let Some(table) = wanted.hold(&self.0) else { return };
                let from =
                    last.map_or(0, |last| table.entries.partition_point(|(key, _)| *key <= last));
                for (key, node) in &table.entries[from..] {
                    if taken == BATCH {
                        break;
                    }
                    last = Some(*key);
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
}

impl<K: Copy + Ord, N> Default for Nodes<K, N> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use core::cell::{Cell, RefCell};

    use super::*;

    /// A node with pages to drop.
    struct Node {
        number: u32,
        pages: Cell<usize>,
    }

    fn node(number: u32) -> KArc<Node> {
        mem::arc(Node { number, pages: Cell::new(2) }).unwrap()
    }

    /// `count` nodes of two pages each, and the table that has them.
    fn filled(count: u32) -> (Nodes<u32, Node>, Vec<KArc<Node>>) {
        let (table, nodes) = (Nodes::new(), (0..count).map(node).collect::<Vec<_>>());
        for node in &nodes {
            table.lock().put(node.number, node).unwrap();
        }
        (table, nodes)
    }

    fn entries(table: &Nodes<u32, Node>) -> usize {
        table.lock().entries.len()
    }

    fn drop_pages(node: &Node, wanted: &mut Wanted) {
        let went = wanted.left().min(node.pages.get());
        node.pages.set(node.pages.get() - went);
        wanted.count(went);
    }

    /// How many pages of the nodes in `table` go when `pages` are wanted.
    fn dropped(table: &Nodes<u32, Node>, pages: usize) -> usize {
        let mut wanted = Wanted::new(pages);
        table.shrink(&mut wanted, drop_pages);
        assert!(!wanted.passed_over());
        wanted.dropped()
    }

    #[test]
    fn a_number_leads_to_its_node_while_it_is_in_use() {
        let (table, mut nodes) = filled(3);
        assert!(KArc::ptr_eq(&table.find(1).unwrap(), &nodes[1]));
        assert!(table.lock().any(|key| key == 1));
        nodes.remove(1);
        assert!(table.find(1).is_none());
        assert!(!table.lock().any(|key| key == 1));
        // Another file has the number, and then none has.
        let other = node(1);
        table.lock().put(1, &other).unwrap();
        assert!(KArc::ptr_eq(&table.lock().take(1).unwrap(), &other));
        assert!(table.find(1).is_none());
        assert_eq!(entries(&table), 2);
    }

    #[test]
    fn a_folder_that_is_looked_through_leaves_few_entries() {
        // Many were in use at once, and few are now.
        let (table, mut nodes) = filled(10_000);
        nodes.truncate(100);
        for number in 10_000..30_000 {
            table.lock().put(number, &node(number)).unwrap();
        }
        assert!(entries(&table) <= 200);
        for node in &nodes {
            assert!(KArc::ptr_eq(&table.find(node.number).unwrap(), node));
        }
    }

    #[test]
    fn a_sync_that_lets_go_of_many_nodes_leaves_no_entry_of_theirs() {
        let (table, mut nodes) = filled(10_000);
        nodes.truncate(50);
        table.let_go(100);
        assert_eq!(entries(&table), 10_000, "too few to look through them all");
        table.let_go(9950);
        assert_eq!(entries(&table), 50);
        assert!(table.lock().entries.capacity() <= FEW);
        assert!(KArc::ptr_eq(&table.find(49).unwrap(), &nodes[49]));
    }

    #[test]
    fn nodes_that_ended_give_their_memory_when_it_is_short() {
        let (table, nodes) = filled(1000);
        drop(nodes);
        table.forget_ended(&mut Wanted::new(1));
        assert_eq!(entries(&table), 0);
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
        assert_eq!(entries(&table), 200);
        assert_eq!(dropped(&table, usize::MAX), 8);
    }

    #[test]
    fn a_table_that_changes_between_batches_misses_no_node_that_stays() {
        let (table, nodes) = filled(100);
        let users = RefCell::new(nodes);
        let mut wanted = Wanted::new(usize::MAX);
        table.shrink(&mut wanted, |node, wanted| {
            if node.number == 0 {
                // The first ten end, and their entries go.
                users.borrow_mut().drain(..10);
                for number in 0..10 {
                    table.lock().take(number);
                }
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
        table.shrink(&mut wanted, drop_pages);
        table.forget_ended(&mut wanted);
        assert_eq!((wanted.dropped(), wanted.passed_over()), (0, true));
        drop(held);
        assert_eq!(dropped(&table, 1), 1);
    }
}
