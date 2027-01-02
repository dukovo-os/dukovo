// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Golden images of a merge, in the variants of every widget's sheet (see
//! `controls::golden`).

use dukui_render::geometry::Size;

use super::{BASE, LIMIT, TIDE, harbor, one, other};
use crate::controls::golden::sheets;
use crate::controls::tests::{Cmd, E};
use crate::merging::tests::moved;
use crate::merging::{Answer, MergeDraft, MergeEdit, Side};
use crate::style::Token;
use crate::versions::{VersionOptions, Versions};
use crate::{
    Decoration, Decorations, IntoElement, Text, TextDocument, col, merge_editor, row, text,
};

/// Some words of `document` in the colors of code.
fn colors(document: &TextDocument) -> Decorations {
    let text = document.to_string();
    let words = ["fn ", "let ", "const "].into_iter().flat_map(|word| {
        let found: Vec<usize> = text.match_indices(word).map(|(at, _)| at).collect();
        let color = move |at| Decoration::new(at..at + word.len() - 1).color(Token::Link);
        found.into_iter().map(color)
    });
    Decorations::new(document, words.collect::<Vec<_>>())
}

fn view(draft: &MergeDraft) -> E {
    let head = |name: &'static str, why: &'static str| {
        col![
            row![text(Text::verbatim(name)).heading_level(4)],
            text(Text::verbatim(why)).caption().muted().single_line()
        ]
    };
    let result = colors(draft.text_so_far());
    merge_editor(draft, |_| Cmd::Save)
        .side(
            Side::One,
            Text::verbatim("moon-phases"),
            head("moon-phases", "Follow the moon, Maren Oakes, yesterday"),
        )
        .side(
            Side::Other,
            Text::verbatim("harbor-search"),
            head("harbor-search", "Ask the harbor for its tide, Ilse Brandt, 3 days ago"),
        )
        .colors(Side::One, &colors(draft.document(Side::One)))
        .colors(Side::Other, &colors(draft.document(Side::Other)))
        .settled_by(Text::verbatim("Settled already"))
        .result(move |editor| editor.decorations(&result))
        .into_element()
}

const WIDE: Size = Size::new(860.0, 620.0);

#[test]
fn a_merge_with_both_taken_and_typed_in() {
    let mut draft = harbor();
    draft.apply(MergeEdit::answer(TIDE, Answer::Both { one_first: true }));
    let text = draft.text_so_far().to_string();
    let (old, new) = (draft.text_so_far().clone(), text.replace("Tide::of(", "moon.tide("));
    let edit = typed(&old, &new);
    draft.apply(MergeEdit::typed(edit));
    sheets("merge", WIDE, &view(&draft));
}

/// The edit that makes `new` of `old`.
fn typed(old: &TextDocument, new: &str) -> crate::Edit {
    let versions = Versions::new(old, &TextDocument::from(new), &VersionOptions::new());
    assert_eq!(versions.changes().len(), 1);
    let text = old.to_string();
    let at = text.find("Tide::of(").expect("the words to replace");
    crate::Edit::replace(at..at + "Tide::of(".len(), "moon.tide(")
}

#[test]
fn a_merge_with_lines_ticked_and_the_text_from_before_open() {
    let mut draft = harbor();
    draft.apply(MergeEdit::answer(TIDE, Answer::Lines(vec![(Side::Other, 0), (Side::One, 0)])));
    draft.apply(MergeEdit::show_before(true));
    sheets("merge-before", Size::new(860.0, 460.0), &view(&draft));
}

#[test]
fn a_narrow_merge_of_what_a_rule_filled_in() {
    sheets("merge-narrow", Size::new(420.0, 560.0), &view(&moved()));
}

#[test]
fn the_examples_are_what_their_names_say() {
    let draft = harbor();
    assert_eq!(draft.places().map(|place| place.region).collect::<Vec<_>>(), [TIDE, LIMIT]);
    assert!(one() != BASE && other() != BASE);
}
