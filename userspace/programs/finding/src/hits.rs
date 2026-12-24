// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where in a name the words are that were looked for, for a window to
//! mark them there.

use std::ops::Range;

use crate::letters::{cut, fold_letter};
use crate::names::{Names, plain};
use crate::question::Question;

/// The bytes of `name` in which the words of `question` are that have to be
/// there, in their order and apart from each other. A word that is not in
/// the name, as it is inside the file or nearly fits, has none.
#[must_use]
pub fn hits(name: &str, question: &Question) -> Vec<Range<usize>> {
    let mut names = Names::default();
    names.add(name);
    // The place in the name of the letter that each folded byte is of.
    let mut letters = Vec::with_capacity(name.len());
    let mut folded = String::new();
    for (at, letter) in name.char_indices() {
        fold_letter(letter, &mut folded);
        letters.resize(folded.len(), at);
    }
    let mut hits: Vec<Range<usize>> = Vec::new();
    for word in question.wanted() {
        let typed = plain(&word.text);
        let mut places = names.all_places(&typed);
        if places.is_empty() && !word.exact {
            // "tax-2026" is in "Tax 2026", each part for itself.
            cut(&typed, |_, part| places.extend(names.all_places(part)));
        }
        hits.extend(places.into_iter().map(|place| {
            // The marks of the last letter go with it.
            letters[place.start]..letters.get(place.end).copied().unwrap_or(name.len())
        }));
    }
    hits.sort_by_key(|hit| (hit.start, hit.end));
    let mut apart: Vec<Range<usize>> = Vec::with_capacity(hits.len());
    for hit in hits {
        match apart.last_mut() {
            Some(last) if hit.start <= last.end => last.end = last.end.max(hit.end),
            _ => apart.push(hit),
        }
    }
    apart
}

#[cfg(test)]
mod tests {
    use super::hits;
    use crate::question::Question;

    /// `name` with brackets around what is marked for `typed`.
    fn marked(name: &str, typed: &str) -> String {
        let mut marked = name.to_owned();
        for hit in hits(name, &Question::read(typed)).into_iter().rev() {
            marked.insert(hit.end, ']');
            marked.insert(hit.start, '[');
        }
        marked
    }

    #[test]
    fn a_word_is_marked_where_a_word_of_the_name_begins_or_else_in_it() {
        assert_eq!(marked("Taxes 2026", "tax"), "[Tax]es 2026");
        assert_eq!(marked("property tax.pdf", "tax"), "property [tax].pdf");
        assert_eq!(marked("syntax tax TaxReport", "tax"), "syntax [tax] [Tax]Report");
        assert_eq!(marked("syntax", "tax"), "syn[tax]");
        assert_eq!(marked("notes.txt", "tax"), "notes.txt");
    }

    #[test]
    fn several_words_are_marked_and_those_that_touch_are_one() {
        assert_eq!(marked("Tax 2026 final", "final tax"), "[Tax] 2026 [final]");
        assert_eq!(marked("taxi", "tax axi"), "[taxi]");
        assert_eq!(marked("Tax 2026.ods", "tax-2026"), "[Tax] [2026].ods");
        assert_eq!(marked("Tax 2026.ods", "\"tax-2026\""), "Tax 2026.ods");
        assert_eq!(marked("Tax draft", "tax -draft kind:pdf"), "[Tax] draft");
    }

    #[test]
    fn letters_that_fold_are_marked_whole() {
        assert_eq!(marked("Cafe\u{301} Straße", "cafe strasse"), "[Cafe\u{301}] [Straße]");
        assert_eq!(marked("Résumé.pdf", "resume"), "[Résumé].pdf");
        assert_eq!(marked("東京都の地図", "京都"), "東[京都]の地図");
        assert_eq!(marked("", "a"), "");
    }
}
