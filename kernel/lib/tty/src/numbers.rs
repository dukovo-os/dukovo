// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The numbers of a folder of pseudo-terminals (`/devices/pts`, or a
//! container's own, ADR 0957): a new terminal takes the lowest free one,
//! as Linux's devpts gives them, and a restored one takes the number it
//! had, which must be free.
//!
//! The kernel keeps a list of places, each holding a terminal or free;
//! these functions say which place to use and leave the list to it. It
//! also counts the machine's pseudo-terminals in all folders together,
//! which [`may_make`] bounds.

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

/// The most pseudo-terminals the machine has in all its folders together,
/// as Linux's `kernel.pty.max` bounds them: a folder of a container's own
/// costs nothing to make, and each terminal holds 20 KiB of the kernel's
/// memory that no domain is charged for.
pub const MACHINE_MAX: usize = 1024;

/// How many of [`MACHINE_MAX`] only the machine's own folder may take, as
/// Linux's `kernel.pty.reserve` keeps them for its first devpts: however
/// many terminals containers make, the machine's own `/devices/pts` can
/// still make all of its 256.
pub const RESERVE: usize = 256;

/// Whether a folder may make one more pseudo-terminal while the machine
/// has `count`: the machine's own (`reserved`) up to [`MACHINE_MAX`], any
/// other up to [`MACHINE_MAX`] less [`RESERVE`], as Linux's
/// `devpts_new_index` decides.
#[must_use]
pub fn may_make(count: usize, reserved: bool) -> bool {
    let limit = if reserved { MACHINE_MAX } else { MACHINE_MAX - RESERVE };
    count < limit
}
