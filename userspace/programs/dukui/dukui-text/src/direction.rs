// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which way a text reads by its own letters.

use icu_properties::CodePointMapData;
use icu_properties::props::BidiClass;

use crate::Direction;

/// The direction of the first strong letter of `text`, as Unicode's
/// bidirectional algorithm finds a paragraph's (rules P2 and P3): what is
/// isolated, as a value is that a message places, counts only where there is
/// no letter beside it, as in "Yesterday, 16:00" of two values. None for a
/// text of digits and signs alone, which reads as what is around it does.
#[must_use]
pub fn first_strong(text: &str) -> Option<Direction> {
    let classes = CodePointMapData::<BidiClass>::new();
    let (mut isolates, mut within) = (0_usize, None);
    for c in text.chars() {
        let direction = match classes.get(c) {
            BidiClass::LeftToRight => Direction::LeftToRight,
            BidiClass::RightToLeft | BidiClass::ArabicLetter => Direction::RightToLeft,
            BidiClass::LeftToRightIsolate
            | BidiClass::RightToLeftIsolate
            | BidiClass::FirstStrongIsolate => {
                isolates += 1;
                continue;
            }
            BidiClass::PopDirectionalIsolate => {
                isolates = isolates.saturating_sub(1);
                continue;
            }
            _ => continue,
        };
        if isolates == 0 {
            return Some(direction);
        }
        within.get_or_insert(direction);
    }
    within
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_letter_that_has_a_direction_gives_the_texts() {
        assert_eq!(first_strong("«3. Lake trip» שלום"), Some(Direction::LeftToRight));
        assert_eq!(first_strong("(2) שלום, lake"), Some(Direction::RightToLeft));
        assert_eq!(first_strong("مرحبا"), Some(Direction::RightToLeft));
        assert_eq!(first_strong("1,137 × 2…"), None);
        assert_eq!(first_strong(""), None);
    }

    #[test]
    fn a_value_that_a_message_places_counts_last() {
        let first = first_strong("\u{2068}שלום.md\u{2069} is in the Trash");
        assert_eq!(first, Some(Direction::LeftToRight));
        let alone = first_strong("\u{2068}2\u{2069}: \u{2068}Yesterday\u{2069}, 16:00");
        assert_eq!(alone, Some(Direction::LeftToRight), "there is no other letter");
    }
}
