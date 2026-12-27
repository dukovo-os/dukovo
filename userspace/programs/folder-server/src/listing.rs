// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What was listed of a place's folders, for whoever reads on in it.
//!
//! The kernel opens a folder again for each part of it that a program
//! reads, and says by a cursor where that goes on. So a cursor names the
//! listing it is of, and a listing is kept until it was read to its end: a
//! program that removes files while it lists them passes over none.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use crate::Listed;

/// How many are kept, for those who read at once, and how many names in all
/// of them beside the newest.
const KEPT_MAX: usize = 4;
const NAMES_MAX: usize = 1 << 20;

/// How long one is kept that nobody reads on in.
const KEPT_FOR: Duration = Duration::from_secs(30);

/// The bits of a cursor that say how far it is in its listing.
const PLACE_BITS: u32 = 32;

struct Listing {
    number: u32,
    node: u64,
    names: Vec<Listed>,
    read: Instant,
}

/// The listings that are read.
#[derive(Default)]
pub(crate) struct Listings {
    /// The one read last at the end.
    kept: VecDeque<Listing>,
    last: u32,
}

impl Listings {
    /// Keeps `names`, what is in folder `node`, and gives the cursor of its
    /// place `from`.
    pub(crate) fn keep(&mut self, node: u64, names: Vec<Listed>, from: u32) -> i64 {
        // Cursors are not negative, and 0 is no listing's.
        self.last = if self.last >= i32::MAX as u32 { 1 } else { self.last + 1 };
        let count = |kept: &VecDeque<Listing>| -> usize {
            kept.iter().map(|listing| listing.names.len()).sum()
        };
        while self.kept.len() >= KEPT_MAX
            || !self.kept.is_empty() && count(&self.kept) + names.len() > NAMES_MAX
        {
            self.kept.pop_front();
        }
        self.kept.push_back(Listing { number: self.last, node, names, read: Instant::now() });
        i64::from(self.last) << PLACE_BITS | i64::from(from)
    }

    /// The names of folder `node` from `cursor` on. The cursor after each is
    /// one more than the one before. None if the listing is no longer kept.
    /// One that was read to its end is let go of.
    pub(crate) fn from(&mut self, node: u64, cursor: i64) -> Option<&[Listed]> {
        self.kept.retain(|listing| listing.read.elapsed() < KEPT_FOR);
        let (number, from) = ((cursor >> PLACE_BITS) as u32, place(cursor) as usize);
        let at = self.kept.iter().position(|kept| kept.number == number && kept.node == node)?;
        let mut listing = self.kept.remove(at)?;
        if from >= listing.names.len() {
            return Some(&[]);
        }
        listing.read = Instant::now();
        self.kept.push_back(listing);
        self.kept.back()?.names.get(from..)
    }
}

/// How far `cursor` is in its listing.
pub(crate) fn place(cursor: i64) -> u32 {
    (cursor & i64::from(u32::MAX)) as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FileType;

    fn names(names: &[&str]) -> Vec<Listed> {
        let kind = FileType::RegularFile;
        names.iter().map(|name| Listed { name: (*name).into(), kind }).collect()
    }

    #[test]
    fn a_listing_goes_on_where_it_was_whatever_was_listed_since() {
        let mut listings = Listings::default();
        let first = listings.keep(7, names(&["a", "b", "c"]), 0);
        assert!(first > 0);
        assert_eq!(listings.from(7, first).unwrap().len(), 3);
        let second = listings.keep(7, names(&["c"]), 0);
        assert_eq!(listings.from(7, first + 2).unwrap(), names(&["c"]));
        assert_eq!(listings.from(7, second).unwrap(), names(&["c"]));
        assert!(listings.from(8, first).is_none(), "another folder's");
    }

    #[test]
    fn a_listing_is_let_go_of_at_its_end_and_when_others_need_the_room() {
        let mut listings = Listings::default();
        let read = listings.keep(7, names(&["a"]), 0);
        assert_eq!(listings.from(7, read + 1), Some(&[][..]));
        assert!(listings.from(7, read).is_none());
        let oldest = listings.keep(7, names(&["a"]), 0);
        for _ in 0..KEPT_MAX {
            listings.keep(7, names(&["a"]), 0);
        }
        assert!(listings.from(7, oldest).is_none());
    }
}
