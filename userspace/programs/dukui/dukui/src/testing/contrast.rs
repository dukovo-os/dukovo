// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an app's own colors are held to by a test of the app: WCAG 2.2's
//! contrast of words and of shapes with what lies under them. DukUI's own
//! tokens are held to it by the theme's tests.

use crate::controls::look::LEAST_CONTRAST;
use crate::style::Color;

/// The least contrast of a shape that a person has to see.
const LEAST_OF_SHAPES: f64 = 3.0;

/// Fails unless words in the color `ink` can be read on each of `grounds`,
/// with a contrast of 4.5 to 1. `what` names the words in the message.
///
/// ```
/// use dukui::prelude::*;
/// use dukui::testing::{assert_shape_shows, assert_words_read};
///
/// let grass = [Color::hex("#1F3B24"), Color::hex("#24452A")];
/// assert_words_read("the points", Color::hex("#FFF6D8"), &grass);
/// // Its edge or its face stands out.
/// assert_shape_shows("a berry", &[Color::hex("#5A0E12"), Color::hex("#F06A5D")], &grass);
/// ```
///
/// The opacity of a color doesn't count: for one that lets another through,
/// give the [`Color::mix`] that shows.
///
/// # Panics
///
/// When they stand out less from one of the grounds, which it names.
#[track_caller]
pub fn assert_words_read(what: &str, ink: Color, grounds: &[Color]) {
    assert_stands_out(what, &[ink], grounds, LEAST_CONTRAST);
}

/// Fails unless a shape stands out from each of `grounds`, with a contrast of
/// 3 to 1. One of its `colors` has to: a berry may show by its face on one
/// ground and by the edge round it on another.
///
/// # Panics
///
/// When none of them does on one of the grounds, which it names.
#[track_caller]
pub fn assert_shape_shows(what: &str, colors: &[Color], grounds: &[Color]) {
    assert_stands_out(what, colors, grounds, LEAST_OF_SHAPES);
}

#[track_caller]
fn assert_stands_out(what: &str, colors: &[Color], grounds: &[Color], least: f64) {
    for ground in grounds {
        let most = colors.iter().map(|color| color.contrast(*ground)).fold(0.0, f64::max);
        assert!(
            most >= least,
            "{what} has a contrast of {most:.2} to 1 with {ground}, and needs {least} to 1"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHITE: Color = Color::hex("#fff");

    #[test]
    fn words_need_more_than_a_shape_does() {
        let gray = Color::hex("#8a8a8a");
        assert_shape_shows("a line", &[gray], &[WHITE]);
        assert_shape_shows("an edge or a face", &[WHITE, gray], &[WHITE]);
        assert_words_read("a word", Color::hex("#767676"), &[WHITE, Color::hex("#fefefe")]);
    }

    #[test]
    #[should_panic(expected = "the points has a contrast of 3.45 to 1 with #ffffff, and needs 4.5")]
    fn words_that_cannot_be_read_are_named_with_their_ground() {
        assert_words_read("the points", Color::hex("#8a8a8a"), &[Color::hex("#000"), WHITE]);
    }
}
