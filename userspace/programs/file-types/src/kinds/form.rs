// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The form in which programs have the list built in: what the crate's build
//! script writes and what the crate reads agree on here.
//!
//! Nothing in it is a pointer. So no program that has the list pays for it as
//! it starts, and what one reads of it is read from the program's file and
//! shared by all that run it.

/// How many bytes of a file its kind is told by, at most.
pub const HEAD: usize = 1024;

/// A slot of a table that has nothing.
pub(crate) const EMPTY: u16 = u16::MAX;

/// The slots of a table in which `word` is looked for, in any case, one after
/// the other. It is in none that comes after an [`EMPTY`] one. A table has a
/// power of two of `slots`, and some are empty.
pub(crate) fn slots(word: &str, slots: usize) -> impl Iterator<Item = usize> {
    // FNV-1a, which is quick for words as short as these.
    let hash = word.bytes().fold(0x811c_9dc5_u32, |hash, byte| {
        (hash ^ u32::from(byte.to_ascii_lowercase())).wrapping_mul(0x0100_0193)
    });
    let first = (hash ^ (hash >> 15)) as usize;
    (0..slots).map(move |next| (first + next) & (slots - 1))
}
