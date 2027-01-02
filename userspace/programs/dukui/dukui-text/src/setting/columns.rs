// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The columns of a text set as code
//! ([`Options::tab_stops`](crate::Options::tab_stops)): how wide each tab
//! is, and how far in a wrapped line's other lines start.
//!
//! A column is as wide as a digit. A tab's end is found by counting the
//! columns before it, not by measuring them, so text in a font of letters
//! of one width has its stops exactly in line, and a letter of another font
//! may put a stop beside the others by the little it is wider. When a tab
//! is as narrow as a space, look at whether the options say `tab_stops`.

use icu_properties::CodePointMapData;
use icu_properties::props::{EastAsianWidth, GeneralCategory, GeneralCategoryGroup};

use super::kept::{self, Shaping};
use super::{Context, build};
use crate::style::Options;

/// The widths columns are counted with, in logical pixels.
#[derive(Clone, Copy)]
pub(super) struct Columns {
    /// How wide a digit is.
    digit: f32,
    /// How wide a space is, which stands for each tab.
    space: f32,
}

/// The columns `shaping`'s text is set in.
pub(super) fn of(cx: &mut Context, shaping: Shaping<'_>) -> Columns {
    let plain = Options { tab_stops: None, weights: Vec::new(), ..shaping.options.clone() };
    let shaping = Shaping { text: "", signs: None, options: &plain, weights: &[], ..shaping };
    kept::columns(cx, shaping, |cx| {
        let mut advance = |text| {
            let mut layout = build(cx, Shaping { text, ..shaping });
            layout.break_all_lines(None);
            #[expect(clippy::cast_possible_truncation, reason = "a scale is a small number")]
            let scale = shaping.scale as f32;
            let clusters = layout.lines().flat_map(|line| line.runs().collect::<Vec<_>>());
            let of = |run: parley::Run<'_, ()>| run.clusters().map(|c| c.advance()).sum::<f32>();
            clusters.map(of).sum::<f32>() / scale
        };
        Columns { digit: advance("0"), space: advance(" ") }
    })
}

impl Columns {
    /// How much room to add after each tab of `text`, with stops every
    /// `stops` columns, by where it is, in logical pixels.
    pub(super) fn tabs(self, text: &str, stops: usize) -> Vec<(usize, f32)> {
        let mut column = 0;
        let mut tabs = Vec::new();
        for (at, character) in text.char_indices() {
            if character == '\t' {
                let next = (column / stops + 1) * stops;
                let width = (next - column) as f32 * self.digit;
                tabs.push((at, width - self.space));
                column = next;
            } else {
                column += columns(character);
            }
        }
        tabs
    }

    /// How far in the first letter of `text` is, in logical pixels.
    pub(super) fn indentation(self, text: &str, stops: usize) -> f32 {
        let blank = text.chars().take_while(|character| matches!(character, ' ' | '\t'));
        let columns = blank.fold(0, |column, character| {
            if character == '\t' { (column / stops + 1) * stops } else { column + 1 }
        });
        columns as f32 * self.digit
    }
}

/// How many columns `character` takes: two for a wide one, as Chinese has,
/// and none for a mark on the one before it.
fn columns(character: char) -> usize {
    if character.is_ascii() {
        return 1;
    }
    let category = CodePointMapData::<GeneralCategory>::new().get(character);
    if GeneralCategoryGroup::NonspacingMark.contains(category) {
        return 0;
    }
    match CodePointMapData::<EastAsianWidth>::new().get(character) {
        EastAsianWidth::Wide | EastAsianWidth::Fullwidth => 2,
        _ => 1,
    }
}
