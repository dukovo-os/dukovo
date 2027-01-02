// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Who the words of the result are from.

use super::super::{Origin, ResultLine};
use super::*;

/// The words of a line that were not there before, with who they are from, and
/// without the spaces around them, which could be of either side.
fn words(draft: &MergeDraft, line: usize) -> (Option<Origin>, Vec<(String, Origin)>) {
    let ResultLine { origin, words } = draft.line(line);
    let text = draft.text_so_far().line(line).unwrap().into_owned();
    let words = words.into_iter().map(|(word, from)| (text[word].trim().to_owned(), from));
    (origin, words.filter(|(word, _)| !word.is_empty()).collect())
}

#[test]
fn a_line_that_was_joined_and_typed_in_says_whose_each_word_is() {
    let mut draft = draft(
        "  .filter(|h| h.tide)\n",
        "  .filter(|h| h.moon || h.tide)\n",
        "  .filter(|h| h.tide && !h.closed)\n",
    );
    let place = draft.here().unwrap().region;
    assert_eq!(draft.line(0), ResultLine::default(), "it is as it was before");
    draft.apply(MergeEdit::answer(place, Answer::Both { one_first: true }));
    let [moon, closed] =
        [("moon || h.".to_owned(), Origin::One), ("&& !h.closed".to_owned(), Origin::Other)];
    assert_eq!(words(&draft, 0), (Some(Origin::Both), vec![moon, closed.clone()]));
    let text = text(&draft);
    let (from, to) = (text.find("h.moon").unwrap(), text.find(" &&").unwrap());
    draft.apply(MergeEdit::typed(Edit::new(
        vec![(from..from, "(".into()), (to..to, " > 2".into())],
        crate::document::EditKind::Typing,
        true,
    )));
    let typed = |sign: &str| (sign.to_owned(), Origin::Typed);
    assert_eq!(
        words(&draft, 0).1,
        [typed("("), ("h.moon ||".to_owned(), Origin::One), typed("> 2"), closed]
    );
    assert_eq!(words(&draft, 0).0, Some(Origin::Both));
}

#[test]
fn lines_are_from_the_side_that_wrote_them() {
    let mut draft = lake();
    let origins = |draft: &MergeDraft| -> Vec<Option<Origin>> {
        (0..draft.text_so_far().lines().len()).map(|line| draft.line(line).origin).collect()
    };
    let (one, other) = (Some(Origin::One), Some(Origin::Other));
    let none = None;
    assert_eq!(origins(&draft)[..10], [none, none, none, none, none, none, one, none, other, none]);
    draft.apply(MergeEdit::answer(SECOND, Answer::Both { one_first: true }));
    let at = text(&draft).find("line 4").unwrap();
    draft.apply(replace(at..at, "a line of my own\n"));
    assert_eq!(origins(&draft)[..6], [none, one, other, none, Some(Origin::Typed), none]);

    let both = draft_by("a\n", "a\nboth\n", "a\nboth\n", Rules::NONE);
    assert_eq!(both.line(1).origin, Some(Origin::Both));
}

#[test]
fn a_line_joined_of_two_regions_says_both() {
    let mut draft = lake();
    // Line 6, which nobody changed, and line 7 of the one side.
    let end = text(&draft).find("\nmoon 7").unwrap();
    draft.apply(replace(end..end + 1, " "));
    let (origin, words) = words(&draft, 5);
    assert_eq!(text(&draft).lines().nth(5), Some("line 6 moon 7"));
    assert_eq!(origin, Some(Origin::One));
    assert!(words.iter().any(|(word, from)| word.contains("moon") && *from == Origin::One));
}
