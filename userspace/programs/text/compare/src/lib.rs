// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

#![forbid(unsafe_code)]

//! Versions of a text: what changed between two of them, and what becomes of
//! three, when two people changed one. For every app that shows such a thing
//! or has to settle it: earlier versions of a document, a file that changed on
//! two computers, settings after an update, code.
//!
//! Nothing here draws, reads a file or knows a language. Texts come in as
//! bytes and answers go out as ranges of lines and bytes, so a view is built
//! on top and a grammar is asked beside it.
//!
//! # The parts
//!
//! - [`compare`] finds the changed lines of two texts, those that Git shows:
//!   `compare` numbers the lines, `histogram` finds the ones both have, and
//!   `slide` moves each change to where a person would mark it.
//! - [`pairs`] says which line of a change became which, and [`changed_words`]
//!   what changed inside it.
//! - [`moved`] finds the blocks that are at another place.
//! - [`Merge`] brings three texts together. Without a [`Rule`] it is Git's
//!   merge. Each rule settles places that Git leaves, can be switched off by
//!   itself in [`Rules`], and puts its name on what it did. Only the two that
//!   cannot change a meaning, [`Rule::SameChange`] and [`Rule::OnlySpaces`],
//!   settle a place for good; what the others fill in waits to be looked over.
//!   The person can take any of it back into their own hands, and what one
//!   side alone changed as well ([`Merge::make_place`]).
//! - [`names_after`] finds what no comparison of lines can see: a name that is
//!   used and gone, or there twice.
//!
//! # When a merge looks wrong
//!
//! 1. Merge the same three texts with [`Rules::NONE`]. If the text is wrong
//!    there too, hold it against `git merge-file --diff3`, and look in
//!    `merge/regions.rs`, or in `histogram.rs` if [`compare`] shows other lines
//!    than `git diff --histogram` does.
//! 2. If not, ask [`Merge::state`] for the place: the rule that it names has a
//!    file of its own, or is in `merge/join.rs` ([`Rule::Neighbors`] and
//!    [`Rule::Words`]), `merge/list.rs` ([`Rule::List`]) or
//!    `merge/structure.rs` ([`Rule::Moved`]).
//! 3. A place that is open though a rule should fit: [`Merge::warning`] tells
//!    of operators, `merge/doubt.rs` has the signs that both sides did one
//!    thing, and `merge/proof.rs` opens what brought an error of grammar.
//!
//! The test `against_git` holds all of this to Git itself, on three thousand
//! made-up texts.

mod compare;
mod histogram;
mod lines;
mod merge;
mod moved;
mod names;
mod pairs;
mod slide;
mod words;

pub use compare::{Change, Options, Spaces, compare};
pub use lines::Lines;
pub use merge::{
    Answer, Kind, List, Merge, Open, Proof, Ranges, Region, Rule, Rules, Side, State, Structure,
    Structures, TextSoFar, Warning, carry,
};
pub use moved::{Moved, moved};
pub use names::{Defined, Finding, Names, names_after};
pub use pairs::pairs;
pub use words::{ChangedWords, changed_words};
