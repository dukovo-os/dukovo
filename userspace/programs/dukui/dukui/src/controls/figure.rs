// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `figure(label, value)`: a number that counts, with the words that say
//! what it is. In a strip over a game or a bar it is a small label and the
//! value beside it, large; `.tile()` puts it on a card with the value over
//! its label, as a page of statistics has them side by side. The digits are
//! all as wide, so a number that goes up keeps its place, and the screen
//! reader hears both as one: "Moves, 27".

use dukui_text::{BRAND_FAMILY, Numerals, TextStyle, Weight};

use super::{card, text};
use crate::Text;
use crate::element::{Element, IntoElement, MadeAt};
use crate::layout::{Align, Arrangement, arrange};
use crate::style::Elevation;

/// How large the label of a figure is, its value, and the value on a tile.
const LABEL: f32 = 12.0;
const VALUE: f32 = 18.0;
const TILE_VALUE: f32 = 21.0;

/// The room between the two, and on a tile.
const BESIDE: f64 = 7.0;
const UNDER: f64 = 1.0;

/// The least height of a tile, so that a page of them has them equally high.
const TILE_HIGH: f64 = 78.0;

/// A number with its label, as [`figure`] makes it.
#[derive(Clone, Debug)]
pub struct Figure {
    label: Text,
    value: Text,
    tile: bool,
    /// Where the app's code made it.
    made: MadeAt,
}

/// The number `value`, as `format::number` or `format::clock` writes it, and
/// the `label` that says what it counts.
///
/// ```
/// # use dukui::prelude::*;
/// # fn strip(moves: u32, time: Text) -> Element<()> {
/// row![
///     figure(Text::verbatim("Moves"), format::number(moves)),
///     figure(Text::verbatim("Time"), time),
/// ]
/// .into_element()
/// # }
/// ```
#[must_use]
#[track_caller]
pub fn figure(label: impl Into<Text>, value: impl Into<Text>) -> Figure {
    Figure { label: label.into(), value: value.into(), tile: false, made: MadeAt::here() }
}

impl Figure {
    /// Puts it on a card, the value over its label.
    #[must_use]
    pub fn tile(mut self) -> Figure {
        self.tile = true;
        self
    }
}

impl<C: 'static> IntoElement<C> for Figure {
    fn into_element(self) -> Element<C> {
        let value = |style: TextStyle| {
            let style = style.weight(Weight::Semibold).numerals(Numerals::Tabular);
            text(self.value.clone()).style(style)
        };
        let shown = if self.tile {
            let value = value(TextStyle::body().size(TILE_VALUE)).into_element();
            let label = text(self.label.clone()).muted().into_element();
            let both = arrange(Arrangement::Col, [value, label]).spacing(UNDER);
            // A part of its page, as a table is, and no card that lies on it.
            card(both).min_height(TILE_HIGH).shadow(Elevation::Flat)
        } else {
            let value = value(TextStyle::body().font(BRAND_FAMILY).size(VALUE)).single_line();
            let label = text(self.label.clone()).style(TextStyle::body().size(LABEL));
            let both = [label.single_line().into_element(), value.into_element()];
            arrange(Arrangement::Row, both).spacing(BESIDE).align(Align::Baseline)
        };
        shown.read_as_one().made(self.made)
    }
}
