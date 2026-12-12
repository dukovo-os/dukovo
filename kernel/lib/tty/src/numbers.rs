// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The numbers of a folder of pseudo-terminals (`/devices/pts`, or a
//! container's own, ADR 0957): a new terminal takes the lowest free one,
//! as Linux's devpts gives them, and a restored one takes the number it
//! had, which must be free.
//!
//! The kernel keeps a list of places, each holding a terminal or free;
//! these functions say which place to use and leave the list to it.

/// Where a terminal goes among a folder's places.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// A free place the list has.
    Free(usize),
    /// A place past the list's end: the list grows to hold it, its new
    /// places before it free.
    Past(usize),
}

impl Place {
    /// The terminal's number.
    #[must_use]
    pub fn number(self) -> usize {
        match self {
            Place::Free(number) | Place::Past(number) => number,
        }
    }
}

/// The place a new terminal takes among `len` places, at most `max` of
/// them, of which `taken` says which hold a terminal: the lowest free one,
/// or `None` if all `max` are taken.
pub fn lowest_free(len: usize, max: usize, taken: impl Fn(usize) -> bool) -> Option<Place> {
    match (0..len.min(max)).find(|&at| !taken(at)) {
        Some(at) => Some(Place::Free(at)),
        None if len < max => Some(Place::Past(len)),
        None => None,
    }
}

/// The place a restored terminal numbered `number` takes, which must be
/// free and below `max`: `None` if it is not.
pub fn exactly(
    len: usize,
    max: usize,
    number: usize,
    taken: impl Fn(usize) -> bool,
) -> Option<Place> {
    if number >= max {
        return None;
    }
    if number >= len {
        return Some(Place::Past(number));
    }
    (!taken(number)).then_some(Place::Free(number))
}
