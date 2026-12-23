// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The slots that calls under way are to fill, which no other call takes
//! meanwhile (ADR 0611).
//!
//! A call that gives a program a new descriptor looks for a free slot
//! first, and may then wait long for what goes in it: a connection, a
//! named pipe's other end, a slow disk. Linux sets the number aside before
//! the call does its work, so that nothing is made or taken for a
//! descriptor that another thread has filled by then.

use alloc::collections::TryReserveError;
use alloc::vec::Vec;
use core::alloc::Allocator;

/// The claims, in no order: one for each descriptor that a call under way
/// is to fill.
pub struct Claims<A: Allocator>(Vec<Claim, A>);

/// One call's claim on a slot.
#[derive(Clone, Copy)]
struct Claim {
    slot: u32,
    /// The call named the slot itself, to put a file in place of what is
    /// there, as `dup2` does.
    named: bool,
}

impl<A: Allocator> Claims<A> {
    /// No claims, kept in `alloc`'s memory.
    pub fn new_in(alloc: A) -> Self {
        Claims(Vec::new_in(alloc))
    }

    /// Claims the free slot `slot` for a new descriptor; false if a call
    /// has it.
    ///
    /// # Errors
    ///
    /// Without memory to note it.
    pub fn claim(&mut self, slot: u32) -> Result<bool, TryReserveError> {
        self.add(Claim { slot, named: false }, |_| true)
    }

    /// Claims `slot` for a call that named it; false if it is to be a new
    /// descriptor. Several calls may name one slot at once: what each puts
    /// there replaces what the one before it did.
    ///
    /// # Errors
    ///
    /// Without memory to note it.
    pub fn claim_named(&mut self, slot: u32) -> Result<bool, TryReserveError> {
        self.add(Claim { slot, named: true }, |other| !other.named)
    }

    /// Adds `claim`, unless one on the same slot is in its way.
    fn add(
        &mut self,
        claim: Claim,
        in_the_way: impl Fn(&Claim) -> bool,
    ) -> Result<bool, TryReserveError> {
        if self.0.iter().any(|other| other.slot == claim.slot && in_the_way(other)) {
            return Ok(false);
        }
        self.0.try_reserve(1)?;
        // Room was reserved above.
        let _ = self.0.push_within_capacity(claim);
        Ok(true)
    }

    /// Gives one claim on `slot` up, filled or not. Where there are several
    /// they are alike.
    pub fn give_up(&mut self, slot: u32) {
        if let Some(at) = self.0.iter().position(|claim| claim.slot == slot) {
            self.0.swap_remove(at);
        }
    }

    /// Which of the 64 slots from `first` on are claimed, one bit each from
    /// bit 0, as the capability store gives those that are full.
    pub fn among(&self, first: u32) -> u64 {
        let bits = self.0.iter().filter_map(|claim| claim.slot.checked_sub(first));
        bits.filter(|&bit| bit < 64).fold(0, |claimed, bit| claimed | 1 << bit)
    }
}
