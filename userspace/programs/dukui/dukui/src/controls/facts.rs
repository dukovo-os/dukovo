// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `facts([(label, value)])`: what is known of something, a label and what it
//! says under each other in two columns, as on a page of properties. With
//! `.at_ends()` the labels stand at the start and the values at the end, as
//! what a game brought does on its plate.

use crate::element::{Element, IntoElement, MadeAt};
use crate::layout::{Align, Arrangement, Length, Space, arrange, grid, spacer};
use crate::{Text, text};

/// The room between two rows whose values are at the end.
const ROWS: f64 = 5.0;

/// Rows of a label and what it says, as [`facts`] makes them.
pub struct Facts<C> {
    rows: Vec<(Text, Element<C>)>,
    at_ends: bool,
    /// Where the app's code made them.
    made: MadeAt,
}

/// Lists `facts`, each a label and what it says, one under the other. The labels
/// are captions in a column as wide as the widest of them, and the values
/// have the rest of the width, in which text wraps; the label stands beside
/// the first line then. A value is a `text(..)`, or an element where there is
/// more to it, such as a button beside the words.
///
/// ```
/// # use dukui::prelude::*;
/// # fn view([size, owner]: [Text; 2], bytes: Text, name: Text) -> Element<()> {
/// facts([(size, text(bytes)), (owner, text(name).max_lines(2))])
/// .into_element()
/// # }
/// ```
#[track_caller]
pub fn facts<C, V: IntoElement<C>>(facts: impl IntoIterator<Item = (Text, V)>) -> Facts<C> {
    let rows = facts.into_iter().map(|(label, value)| (label, value.into_element())).collect();
    Facts { rows, at_ends: false, made: MadeAt::here() }
}

impl<C> Facts<C> {
    /// Puts each label at the start of its row and its value at the end, for
    /// short values such as numbers that are read down: on a plate or a
    /// receipt. The screen reader hears each row as one.
    #[must_use]
    pub fn at_ends(mut self) -> Facts<C> {
        self.at_ends = true;
        self
    }
}

impl<C> IntoElement<C> for Facts<C> {
    fn into_element(self) -> Element<C> {
        let rows = self.rows.into_iter().enumerate();
        if self.at_ends {
            let rows = rows.map(|(at, (label, value))| {
                let label = text(label).muted().into_element();
                let row = arrange(Arrangement::Row, [label, spacer(), value]);
                row.align(Align::Baseline).read_as_one().key(at)
            });
            return arrange(Arrangement::Col, rows).spacing(ROWS).made(self.made);
        }
        let rows = rows.map(|(at, (label, value))| {
            let label = text(label).caption().into_element();
            let value = value.width(Length::Fill);
            [label.key((at, "label")), value.key((at, "value"))]
                .map(|cell| cell.cell_align(Align::Baseline))
        });
        grid([Length::Shrink, Length::Fill])
            .rows(rows)
            .spacing(Space::Unrelated)
            .line_spacing(Space::Tight)
            .made(self.made)
    }
}
