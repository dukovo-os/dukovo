// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Moving rows (section 13.1): the [`Move`] that `.reorder` sends, and
//! where Alt+Up and Alt+Down take the rows they move.
//!
//! A move names its rows by their keys and its place by a key or a
//! section, never by an index, so the command means the same to `run`
//! whatever the list showed when it was sent, and a script or a client
//! sends the same command a person's keys do (section 9.4).

use std::fmt;
use std::ops::Range;

use crate::Keys;

/// Says which rows moved and where, as `.reorder`'s command gets it. `keys` are the rows moved, in
/// the list's order, and `to` is where they go. `K` is the items' key and `S` the sections', `()`
/// for a list without sections.
#[derive(Clone, PartialEq)]
pub struct Move<K, S = ()> {
    /// The rows moved, in the list's order.
    pub keys: Keys<K>,
    /// Where they go.
    pub to: Place<K, S>,
}

/// Says where moved rows go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place<K, S = ()> {
    /// Before the row of this key.
    Before(K),
    /// Onto the row of this key, as onto a folder. Drops send it, and a
    /// tree's moves and drops past the last row of a folder, which go to
    /// the folder's end.
    On(K),
    /// At the end of this section, in a list with sections.
    EndOf(S),
    /// At the end of the list.
    End,
}

impl<K: fmt::Debug, S: fmt::Debug> fmt::Debug for Move<K, S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Move").field("keys", &self.keys).field("to", &self.to).finish()
    }
}

/// Where a move one place up or down takes rows, by the items' indices.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// Before the item at this index.
    Before(usize),
    /// To the end of this section.
    EndOf(usize),
    /// To the end of the list.
    End,
}

/// Which way Alt and an arrow move items.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Way {
    /// Toward the first item, or else toward the last.
    pub(crate) back: bool,
    /// How many places: one, or in a grid as many as a row of it holds.
    pub(crate) by: usize,
    /// Whether they may go on into another section.
    pub(crate) across: bool,
}

/// Where Alt and an arrow move the items `moved`, which are in the list's
/// order and lie in the sections `sections_of` says, among `count` items,
/// `section` giving each section's items: as many places past the first or
/// the last of them as the way says, or as many as there are, within their
/// section unless they may leave it. None where they cannot move, as at the
/// section's first or last place, or when they lie in two sections.
pub(crate) fn step(
    moved: &[usize],
    count: usize,
    Way { back, by, across }: Way,
    section_of: &dyn Fn(usize) -> Option<usize>,
    section: &dyn Fn(usize) -> Range<usize>,
) -> Option<Step> {
    let (&first, &last) = (moved.first()?, moved.last()?);
    let home = section_of(first);
    if moved.iter().any(|index| section_of(*index) != home) {
        return None;
    }
    let within = home.map_or(0..count, section);
    if back {
        if first > within.start {
            // The rows go before the row above the first of them, or as far
            // back as there is one.
            return Some(Step::Before(first.saturating_sub(by).max(within.start)));
        }
        // At the top of its section, a move across goes to the end of the
        // section above.
        let home = home.filter(|home| across && *home > 0)?;
        return Some(Step::EndOf(home - 1));
    }
    if last + 1 < within.end {
        // The rows go after the row below the last of them: before the one
        // after that, or to the end of the section or the list.
        let after = last + 1 + by;
        return Some(if after < within.end {
            Step::Before(after)
        } else {
            home.map_or(Step::End, Step::EndOf)
        });
    }
    let home = home.filter(|home| across && section(home + 1).start < count)?;
    // At the bottom of its section, a move across goes to the top of the
    // section below, before its first row, or to its end if it is empty.
    let below = section(home + 1);
    Some(if below.is_empty() { Step::EndOf(home + 1) } else { Step::Before(below.start) })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two sections of 3 items, then an empty one.
    fn of(index: usize) -> Option<usize> {
        Some(if index < 3 { 0 } else { 1 })
    }

    fn section(section: usize) -> Range<usize> {
        [0..3, 3..6, 6..6].get(section).cloned().unwrap_or(6..6)
    }

    fn unsectioned(_: usize) -> Option<usize> {
        None
    }

    #[test]
    fn rows_move_one_place_up_or_down_in_a_list_without_sections() {
        let step = |moved: &[usize], back| {
            step(moved, 5, Way { back, by: 1, across: false }, &unsectioned, &section)
        };
        assert_eq!(step(&[2], true), Some(Step::Before(1)));
        assert_eq!(step(&[0], true), None, "the first row goes no higher");
        assert_eq!(step(&[1, 2], false), Some(Step::Before(4)));
        assert_eq!(step(&[3], false), Some(Step::End), "past the last row");
        assert_eq!(step(&[4], false), None);
    }

    #[test]
    fn a_move_by_a_grid_s_row_goes_as_far_as_there_are_places() {
        let step = |moved: &[usize], back| {
            step(moved, 8, Way { back, by: 3, across: false }, &unsectioned, &section)
        };
        assert_eq!(step(&[4], true), Some(Step::Before(1)));
        assert_eq!(step(&[2], true), Some(Step::Before(0)), "less than a row from the first");
        assert_eq!(step(&[1, 2], false), Some(Step::Before(6)));
        assert_eq!(step(&[4], false), Some(Step::End));
        assert_eq!(step(&[7], false), None);
    }

    #[test]
    fn a_move_stops_at_its_section_s_first_and_last_place() {
        let step = |moved: &[usize], back| {
            step(moved, 6, Way { back, by: 1, across: false }, &of, &section)
        };
        assert_eq!(step(&[3], true), None);
        assert_eq!(step(&[1], false), Some(Step::EndOf(0)));
        assert_eq!(step(&[2], false), None);
        assert_eq!(step(&[2, 3], true), None, "rows from two sections do not move together");
    }

    #[test]
    fn a_move_across_sections_goes_to_the_end_of_the_one_above_or_the_top_of_the_one_below() {
        let step = |moved: &[usize], back| {
            step(moved, 6, Way { back, by: 1, across: true }, &of, &section)
        };
        assert_eq!(step(&[3], true), Some(Step::EndOf(0)));
        assert_eq!(step(&[0], true), None, "nothing above the first section");
        assert_eq!(step(&[2], false), Some(Step::Before(3)));
        assert_eq!(step(&[5], false), None, "the last section with items is the end");
    }

    #[test]
    fn a_move_has_a_debug_form_that_names_its_keys_and_place() {
        let moved: Move<u32, &str> = Move { keys: [4, 5].into(), to: Place::EndOf("done") };
        assert_eq!(format!("{moved:?}"), "Move { keys: [4, 5], to: EndOf(\"done\") }");
    }
}
