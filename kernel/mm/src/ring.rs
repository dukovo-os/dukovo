// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A first-in, first-out queue whose items stay where they were put: it
//! goes round its slots, so that adding and taking one cost the same
//! however full it is, under a spin lock too. A queue that moves its items
//! down to use the slots taken before them moves all of them for every
//! second item once it is nearly full and may not grow. It gets slots only
//! when it is told to, for a holder that is charged for them. (The
//! kernel's `alloc` has no `VecDeque`, which grows without saying so when
//! it cannot.)

use alloc::vec::Vec;
use core::alloc::Allocator;

/// A queue of `T` in slots from `A`, none at first.
pub struct Ring<T, A: Allocator> {
    /// Every slot, in use or not.
    slots: Vec<Option<T>, A>,
    /// The slot of the first item.
    head: usize,
    len: usize,
}

impl<T, A: Allocator> Ring<T, A> {
    /// The bytes a slot takes.
    pub const SLOT_BYTES: usize = size_of::<Option<T>>();

    /// An empty queue without slots, which gets them from `alloc`.
    pub fn new_in(alloc: A) -> Ring<T, A> {
        Ring { slots: Vec::new_in(alloc), head: 0, len: 0 }
    }

    /// How many items wait.
    pub fn len(&self) -> usize {
        self.len
    }

    /// Whether no item waits.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// How many slots it has, used or not.
    pub fn slots(&self) -> usize {
        self.slots.len()
    }

    /// Adds `more` slots and no more; says whether there was memory for
    /// them. Every item may move, so that a queue that is to grow far adds
    /// as many slots as it has.
    pub fn grow(&mut self, more: usize) -> bool {
        if self.slots.try_reserve_exact(more).is_err() {
            return false;
        }
        // The new slots come after the last item, not between two.
        self.slots.rotate_left(self.head);
        self.head = 0;
        for _ in 0..more {
            // There is room for each.
            let _ = self.slots.push_within_capacity(None);
        }
        true
    }

    /// The slot of the item `index` after the first.
    fn slot(&self, index: usize) -> usize {
        let at = self.head + index;
        if at < self.slots.len() { at } else { at - self.slots.len() }
    }

    /// Adds `item` at the back; gives it back if every slot is in use.
    pub fn push_back(&mut self, item: T) -> Result<(), T> {
        if self.len == self.slots.len() {
            return Err(item);
        }
        let at = self.slot(self.len);
        self.slots[at] = Some(item);
        self.len += 1;
        Ok(())
    }

    /// Takes the item at the front.
    pub fn pop_front(&mut self) -> Option<T> {
        let item = self.slots.get_mut(self.head)?.take()?;
        self.head = self.slot(1);
        self.len -= 1;
        Some(item)
    }

    /// The item at the front.
    pub fn front(&self) -> Option<&T> {
        self.slots.get(self.head)?.as_ref()
    }

    /// The item at the back, the one added last.
    pub fn back(&self) -> Option<&T> {
        let last = self.len.checked_sub(1)?;
        self.slots[self.slot(last)].as_ref()
    }
}

#[cfg(test)]
mod tests {
    use std::alloc::Global;
    use std::boxed::Box;
    use std::collections::VecDeque;

    use super::*;

    #[test]
    fn it_gives_its_items_in_their_order_however_it_goes_round_and_grows() {
        let mut ring: Ring<u32, Global> = Ring::new_in(Global);
        assert_eq!((ring.push_back(0), ring.pop_front(), ring.back()), (Err(0), None, None));
        let mut wanted = VecDeque::new();
        let mut next = 0;
        // Each step takes some and adds until it is full, then grows with
        // its first item in a slot of the middle.
        for step in 1..200usize {
            for _ in 0..step % 7 {
                assert_eq!(ring.pop_front(), wanted.pop_front());
            }
            while ring.push_back(next).is_ok() {
                wanted.push_back(next);
                next += 1;
            }
            assert_eq!(ring.len(), ring.slots());
            assert_eq!((ring.front(), ring.back()), (wanted.front(), wanted.back()));
            if step % 5 == 0 {
                let slots = ring.slots();
                assert!(ring.grow(step));
                assert_eq!((ring.slots(), ring.len()), (slots + step, wanted.len()));
            }
        }
        while let Some(item) = ring.pop_front() {
            assert_eq!(Some(item), wanted.pop_front());
        }
        assert!(ring.is_empty() && wanted.is_empty());
        assert_eq!((ring.front(), ring.back()), (None, None));
    }

    #[test]
    fn the_items_of_a_nearly_full_one_do_not_move() {
        let mut ring: Ring<Box<u32>, Global> = Ring::new_in(Global);
        assert!(ring.grow(64));
        for n in 0..63 {
            ring.push_back(Box::new(n)).unwrap();
        }
        // A reader takes one event for each that comes.
        for n in 63..1000 {
            let kept = &raw const *ring.slots[ring.slot(1)].as_ref().unwrap();
            assert_eq!(ring.pop_front().as_deref(), Some(&(n - 63)));
            ring.push_back(Box::new(n)).unwrap();
            assert_eq!(&raw const *ring.front().unwrap(), kept);
            assert_eq!(ring.slots(), 64);
        }
    }
}
