// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What stands over the result: how the lines of the place came, the ways to
//! the next one and to the one before, and what was there before.

use std::rc::Rc;

use super::answers::{Make, inset};
use super::words::{Names, place_in_words};
use crate::command::{Commands, Uses};
use crate::controls::PastEnd;
use crate::element::{Element, IntoElement};
use crate::layout::{Align, Inset, Space, row_ends};
use crate::merging::{MergeDraft, MergeEdit, Side, Standing};
use crate::style::Ground;
use crate::{Text, link, row, text, wrap};

/// What makes the link that goes on past an end, with these words.
pub(super) type Ends<C> = Rc<dyn Fn(PastEnd, Text) -> Element<C>>;

/// "Result  both, and you typed", and Previous and Next.
pub(super) fn over_result<C, G>(
    draft: &MergeDraft,
    names: &Names,
    make: &Make<G>,
    ends: Option<&Ends<C>>,
) -> Element<C>
where
    C: Uses<G> + 'static,
    G: Commands,
{
    let title = text(Text::message("dukui-merge-result")).subheading();
    let count = draft.places().count();
    // What a rule did stands beside the buttons that accept it.
    let here = draft.here().filter(|place| place.standing() != Standing::LookOver || place.typed);
    let how = here.map(|place| {
        names.how(draft, place.region).unwrap_or_else(|| place_in_words(&place, count))
    });
    let how = how.map_or_else(Element::empty, |how| text(how).muted().into_element());
    let way = |forward: bool| {
        let words =
            Text::message(if forward { "dukui-merge-next" } else { "dukui-merge-previous" });
        if let Some(next) = draft.next_place(forward) {
            return link(make(MergeEdit::go_to(next))).words(words).into_element();
        }
        match ends {
            Some(ends) => ends(if forward { PastEnd::Next } else { PastEnd::Previous }, words),
            None => text(words).muted().into_element(),
        }
    };
    row_ends(
        wrap![title, how].spacing(Space::Related),
        row![way(false), way(true)].spacing(Space::Unrelated).align(Align::Center),
    )
    .padding(inset())
    .ground(Ground::Pane)
}

/// The room around the line from before, which belongs to the text below it.
fn low() -> Inset {
    Inset::vertical(Space::Tight).horizontal(Space::Margin)
}

/// The first line from before at the place that the person is at, and how many
/// more there are.
pub(super) fn was_before<C: 'static>(draft: &MergeDraft) -> Element<C> {
    let Some(place) = draft.here() else { return Element::empty() };
    let lines = &draft.regions()[place.region].lines.base;
    let Some(first) = lines.clone().next() else {
        return text(Text::message("dukui-merge-nothing-before")).caption().muted().padding(low());
    };
    let before = draft.changed(Side::One).text(crate::versions::Side::Old);
    let first = before.line(first as usize).trim();
    let more = if lines.len() > 1 {
        let more = Text::message("dukui-merge-more-lines").arg("count", lines.len() - 1);
        text(more).caption().muted().into_element()
    } else {
        Element::empty()
    };
    row![
        text(Text::message("dukui-merge-was-before")).caption().muted(),
        text(Text::data(first)).mono().muted().single_line(),
        more,
    ]
    .spacing(Space::Related)
    .align(Align::Center)
    .padding(low())
}
