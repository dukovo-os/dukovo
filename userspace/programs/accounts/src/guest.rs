// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The guest (ADR 1126): an account anyone may sign in to at the sign-in
//! screen without a password, once the owner turns it on, whose every
//! trace authd(8) erases at its sign-out.
//!
//! Each guest session has a number of its own, from a block kept for
//! guests, [`FIRST`] to [`LAST`], which no other account gets
//! ([`crate::free_number`] stops below it). authd gives the account the
//! next number of the block, in turn, as it erases the last session, so
//! that nothing an earlier guest left that is keyed by its number (a log
//! record, a crash report, a file on a removable disk) is the next
//! guest's to read. After [`LAST`] comes [`FIRST`] again.

use std::ops::RangeInclusive;

/// The guest's account name.
pub const NAME: &str = "guest";

/// The guest's full name, which its tile shows.
pub const FULL_NAME: &str = "Guest";

/// The first number of the guests' block.
pub const FIRST: u32 = 59000;

/// The last number of the guests' block: the last of people's too.
pub const LAST: u32 = crate::LAST_USER;

/// The guests' block.
pub const BLOCK: RangeInclusive<u32> = FIRST..=LAST;

/// The number the next guest session gets, after `last`, the one the last
/// session had, if any: the next of the block in turn, coming around
/// after [`LAST`], that `taken` does not say an account or a group holds.
/// Never `last` itself; `None` when every other number is held.
pub fn next_number(last: Option<u32>, taken: impl Fn(u32) -> bool) -> Option<u32> {
    let size = LAST - FIRST + 1;
    let start = match last {
        Some(number) if BLOCK.contains(&number) => number - FIRST + 1,
        _ => 0,
    };
    (0..size)
        .map(|step| FIRST + (start + step) % size)
        .find(|&number| Some(number) != last && !taken(number))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_guest_takes_the_first_number() {
        assert_eq!(next_number(None, |_| false), Some(FIRST));
        // A number outside the block, as a hand's edit may leave, starts
        // it again.
        assert_eq!(next_number(Some(1000), |_| false), Some(FIRST));
    }

    #[test]
    fn each_guest_takes_the_next_number_in_turn() {
        assert_eq!(next_number(Some(FIRST), |_| false), Some(FIRST + 1));
        assert_eq!(next_number(Some(59_500), |_| false), Some(59_501));
    }

    #[test]
    fn after_the_last_number_comes_the_first() {
        assert_eq!(next_number(Some(LAST), |_| false), Some(FIRST));
        assert_eq!(next_number(Some(LAST - 1), |n| n == LAST), Some(FIRST));
    }

    #[test]
    fn a_number_another_holds_is_passed_over() {
        let taken = |n: u32| n == FIRST + 1 || n == FIRST + 2;
        assert_eq!(next_number(Some(FIRST), taken), Some(FIRST + 3));
    }

    #[test]
    fn the_last_number_is_never_given_again_at_once() {
        // Every other number held: there is none to give.
        assert_eq!(next_number(Some(59_123), |n| n != 59_123), None);
        assert_eq!(next_number(None, |_| true), None);
    }
}
