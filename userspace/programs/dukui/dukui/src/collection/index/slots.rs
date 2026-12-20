// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The strip's slots: which sections a strip of a given height shows, and
//! which section a press at a given height means.
//!
//! A strip with room for fewer slots than there are sections gives each
//! slot a run of sections and names it by the first, as a phone's list of
//! contacts does when the alphabet does not fit.

/// How tall a slot is at least, in logical pixels, so a pointer can pick
/// one and its name can be read.
pub(crate) const LEAST_SLOT: f64 = 18.0;

/// The longest a name is whole in the strip, in characters; a longer one
/// shows its first character.
const LONGEST_SHORT_NAME: usize = 4;

/// How many slots a strip `height` tall has for `sections` sections.
pub(crate) fn slot_count(sections: usize, height: f64) -> usize {
    // A height that is not a number, or is negative, holds no slot.
    let room = (height / LEAST_SLOT).floor().max(0.0);
    sections.min(room as usize)
}

/// The slot that holds `section`, of `slots` for `sections` sections.
pub(crate) fn slot_of(section: usize, sections: usize, slots: usize) -> usize {
    section * slots / sections
}

/// The first section of `slot`, of `slots` for `sections` sections.
pub(crate) fn first_of(slot: usize, sections: usize, slots: usize) -> usize {
    (slot * sections).div_ceil(slots)
}

/// The slot a press `along` a strip `height` tall is in, of `slots`.
pub(crate) fn slot_at(along: f64, height: f64, slots: usize) -> usize {
    let at = (along / height * slots as f64).floor().max(0.0) as usize;
    at.min(slots - 1)
}

/// What the strip shows of a section's name: the name when it is short,
/// else its first character, as a letter stands for a section of names.
pub(crate) fn short(name: &str) -> String {
    if name.chars().count() <= LONGEST_SHORT_NAME {
        return name.to_owned();
    }
    name.chars().take(1).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_strip_has_a_slot_for_each_section_that_fits_and_no_more() {
        assert_eq!(slot_count(26, 600.0), 26);
        assert_eq!(slot_count(100, 180.0), 10);
        assert_eq!(slot_count(3, 600.0), 3);
        assert_eq!(slot_count(26, 10.0), 0);
        assert_eq!(slot_count(26, -5.0), 0);
        assert_eq!(slot_count(26, f64::NAN), 0);
    }

    #[test]
    fn every_slot_starts_at_the_first_section_that_is_in_it() {
        for (sections, slots) in [(26, 26), (26, 10), (100, 7), (5, 3), (1, 1), (1_000, 33)] {
            for slot in 0..slots {
                let first = first_of(slot, sections, slots);
                assert_eq!(slot_of(first, sections, slots), slot, "{sections} in {slots}");
                if first > 0 {
                    assert_eq!(slot_of(first - 1, sections, slots), slot - 1);
                }
            }
            assert_eq!(slot_of(sections - 1, sections, slots), slots - 1);
        }
    }

    #[test]
    fn a_press_is_in_the_slot_it_lies_over_and_a_drag_past_an_end_is_in_the_end_slot() {
        assert_eq!(slot_at(0.0, 100.0, 10), 0);
        assert_eq!(slot_at(9.9, 100.0, 10), 0);
        assert_eq!(slot_at(10.0, 100.0, 10), 1);
        assert_eq!(slot_at(99.9, 100.0, 10), 9);
        assert_eq!(slot_at(250.0, 100.0, 10), 9);
        assert_eq!(slot_at(-30.0, 100.0, 10), 0);
    }

    #[test]
    fn a_short_name_shows_whole_and_a_long_one_by_its_first_character() {
        assert_eq!(short("A"), "A");
        assert_eq!(short("2024"), "2024");
        assert_eq!(short("Today"), "T");
        assert_eq!(short("Éclair"), "É");
        assert_eq!(short(""), "");
    }
}
