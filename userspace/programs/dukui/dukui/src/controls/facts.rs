// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `facts([(label, value)])`: what is known of something, a label and what it
//! says under each other in two columns, as on a page of properties.

use crate::element::{Element, IntoElement};
use crate::layout::{Align, Length, Space, grid};
use crate::{Text, text};

/// `facts`, each a label and what it says, one under the other. The labels
/// are captions in a column as wide as the widest of them, and the values
/// have the rest of the width, in which text wraps; the label stands beside
/// the first line then. A value is a `text(..)`,
/// or an element where there is more to it, such as a button beside the
/// words.
///
/// ```
/// # use dukui::prelude::*;
/// # fn view(size: Text, owner: Text) -> Element<()> {
/// facts([
///     (t!("size"), text(size)),
///     (t!("owner"), text(owner).max_lines(2)),
/// ])
/// # }
/// ```
#[track_caller]
pub fn facts<C, V: IntoElement<C>>(facts: impl IntoIterator<Item = (Text, V)>) -> Element<C> {
    let rows = facts.into_iter().enumerate().map(|(at, (label, value))| {
        let label = text(label).caption().into_element();
        let value = value.into_element().width(Length::Fill);
        [label.key((at, "label")), value.key((at, "value"))]
            .map(|cell| cell.cell_align(Align::Baseline))
    });
    grid([Length::Shrink, Length::Fill])
        .rows(rows)
        .spacing(Space::Unrelated)
        .line_spacing(Space::Tight)
}
