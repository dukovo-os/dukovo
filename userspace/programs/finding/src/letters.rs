// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Text as a search sees it.
//!
//! [`fold`] takes away what a person leaves out when they type: capitals,
//! the accents of Latin, Greek and Cyrillic, the marks of kana, and forms
//! that only look different. [`cut`] parts a text into its words, as
//! Unicode's properties tell letters and digits from what stands between
//! them.
//!
//! Chinese, Japanese, Thai, Lao, Khmer and Burmese are written without
//! spaces, and where one of their words ends only a dictionary knows. So a
//! run of their letters is cut into pairs of neighbors, 東京都 into 東京
//! and 京都. Whatever is typed is cut the same way, and is found wherever
//! its pairs are.

use std::ops::Range;

use icu_casemap::CaseMapperBorrowed;
use icu_normalizer::DecomposingNormalizerBorrowed;
use icu_properties::props::{Diacritic, GeneralCategory, GeneralCategoryGroup, Script};
use icu_properties::{CodePointMapData, CodePointSetData};

/// How many bytes of a word count: what is longer is no word a person
/// types to its end.
const WORD_MOST: usize = 64;

/// `text` as a search sees it.
#[must_use]
pub fn fold(text: &str) -> String {
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    let mut folded = String::with_capacity(text.len());
    for letter in text.chars() {
        fold_letter(letter, &mut folded);
    }
    folded
}

/// Adds to `folded` what `letter` is to a search: nothing for a mark that
/// is taken away, and two letters for one such as "ß".
pub(crate) fn fold_letter(letter: char, folded: &mut String) {
    if letter.is_ascii() {
        folded.push(letter.to_ascii_lowercase());
        return;
    }
    let apart = DecomposingNormalizerBorrowed::new_nfkd();
    let mut buffer = [0; 4];
    let lower = CaseMapperBorrowed::new().fold_string(letter.encode_utf8(&mut buffer)).into_owned();
    for part in apart.normalize_iter(lower.chars()).filter(|&part| !is_left_out(part)) {
        folded.push(match part {
            // Letters with a stroke are made of no two parts.
            'ø' => 'o',
            'ł' => 'l',
            'đ' => 'd',
            // The index is one for every language, so the two letters that
            // Turkish has here are one, too.
            'ı' => 'i',
            // Some of the forms that only look different are capitals.
            _ => part.to_lowercase().next().unwrap_or(part),
        });
    }
}

/// Whether `letter` is an accent of Latin, Greek or Cyrillic, a mark that
/// any script may have, as those of kana, or a sign that is not seen, as
/// the soft hyphen. The marks of other scripts are part of how their words
/// are written.
fn is_left_out(letter: char) -> bool {
    let category = CodePointMapData::<GeneralCategory>::new().get(letter);
    if category == GeneralCategory::Format {
        return true;
    }
    matches!(category, GeneralCategory::NonspacingMark | GeneralCategory::EnclosingMark)
        && CodePointSetData::new::<Diacritic>().contains(letter)
        && matches!(
            CodePointMapData::<Script>::new().get(letter),
            Script::Inherited | Script::Latin | Script::Greek | Script::Cyrillic
        )
}

/// What a letter is to a word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Part {
    /// It stands between words.
    None,
    /// It is a letter or digit of a script that parts its words.
    Letter,
    /// It is a letter of a script that does not.
    Unparted,
    /// It belongs to the letter before it.
    Mark,
}

impl Part {
    pub(crate) fn of(letter: char) -> Part {
        if letter.is_ascii() {
            return if letter.is_ascii_alphanumeric() { Part::Letter } else { Part::None };
        }
        let category = CodePointMapData::<GeneralCategory>::new().get(letter);
        // The joiners and the soft hyphen stand inside words.
        if GeneralCategoryGroup::Mark.contains(category) || category == GeneralCategory::Format {
            return Part::Mark;
        }
        match CodePointMapData::<Script>::new().get(letter) {
            Script::Han
            | Script::Hiragana
            | Script::Katakana
            | Script::Thai
            | Script::Lao
            | Script::Khmer
            | Script::Myanmar
                if letter.is_alphabetic() =>
            {
                Part::Unparted
            }
            // The long vowel of kana belongs to both of its scripts.
            _ if letter == 'ー' => Part::Unparted,
            _ if letter.is_alphanumeric() => Part::Letter,
            _ => Part::None,
        }
    }
}

/// Gives `each` the words of `text`, folded, with the bytes of the text
/// that each was made from.
pub fn cut(text: &str, mut each: impl FnMut(Range<usize>, &str)) {
    let mut word = String::new();
    let mut from = 0;
    while let Some((run, unparted)) = next_run(text, from) {
        from = run.end;
        if unparted {
            pairs(text, run, &mut word, &mut each);
        } else {
            word.clear();
            if text[run.clone()].is_ascii() {
                word.push_str(&text[run.start..run.end.min(run.start + WORD_MOST)]);
                word.make_ascii_lowercase();
            } else {
                for letter in text[run.clone()].chars() {
                    fold_letter(letter, &mut word);
                    if word.len() >= WORD_MOST {
                        word.truncate(word.floor_char_boundary(WORD_MOST));
                        break;
                    }
                }
            }
            give(&run, &word, &mut each);
        }
    }
}

/// Gives `each` the `word` that was made of the text at `place`. Folding
/// makes signs and spaces of some letters, "(1)" of "⑴" and a sentence of
/// "ﷺ", so it may be several.
fn give(place: &Range<usize>, word: &str, each: &mut impl FnMut(Range<usize>, &str)) {
    if word.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
        if !word.is_empty() {
            each(place.clone(), word);
        }
        return;
    }
    let words = word.split(|letter| Part::of(letter) == Part::None);
    for word in words.filter(|word| !word.is_empty()) {
        each(place.clone(), word);
    }
}

/// The next letters of one kind at or after `from`, with the marks among
/// them, and whether their script parts no words.
fn next_run(text: &str, from: usize) -> Option<(Range<usize>, bool)> {
    let bytes = text.as_bytes();
    // Most text is ASCII, whose letters are told without a look at any table.
    let start =
        from + bytes[from..].iter().position(|b| b.is_ascii_alphanumeric() || *b >= 0x80)?;
    let mut letters = text[start..].char_indices().map(|(at, c)| (start + at, Part::of(c)));
    let (start, first) = letters.find(|(_, part)| matches!(part, Part::Letter | Part::Unparted))?;
    let end = letters.find(|&(_, part)| part != first && part != Part::Mark);
    Some((start..end.map_or(text.len(), |(at, _)| at), first == Part::Unparted))
}

/// Gives `each` every two letters of `run` that stand side by side, or its
/// one letter.
fn pairs(
    text: &str,
    run: Range<usize>,
    word: &mut String,
    each: &mut impl FnMut(Range<usize>, &str),
) {
    word.clear();
    // The letter before: where it stands in the text, and in `word`.
    let mut before: Option<(Range<usize>, usize)> = None;
    let mut paired = false;
    let mut letters =
        text[run.clone()].char_indices().map(|(at, c)| (run.start + at, c)).peekable();
    while let Some((start, letter)) = letters.next() {
        let second = word.len();
        fold_letter(letter, word);
        let mut end = start + letter.len_utf8();
        while let Some((at, mark)) = letters.next_if(|&(_, c)| Part::of(c) == Part::Mark) {
            fold_letter(mark, word);
            end = at + mark.len_utf8();
        }
        if let Some((before, _)) = &before {
            give(&(before.start..end), word, each);
            word.drain(..second);
            paired = true;
        }
        before = Some((start..end, second));
    }
    if let Some((only, _)) = before.filter(|_| !paired) {
        give(&only, word, each);
    }
}

#[cfg(test)]
mod tests {
    use super::{cut, fold};

    fn words(text: &str) -> Vec<String> {
        let mut words = Vec::new();
        cut(text, |_, word| words.push(word.to_owned()));
        words
    }

    #[test]
    fn capitals_accents_and_width_fold_away() {
        for (text, folded) in [
            ("Éditeur", "editeur"),
            ("E\u{301}DITEUR", "editeur"),
            ("Ｔｅｒｍ１", "term1"),
            ("Straße", "strasse"),
            ("Øre Łódź", "ore lodz"),
            ("ΟΔΌΣ", "οδοσ"),
            ("ﬁles", "files"),
            ("Iıİi", "iiii"),
            ("ガ", "カ"),
            ("co\u{ad}op", "coop"),
            ("Tax_2026.ODS", "tax_2026.ods"),
        ] {
            assert_eq!(fold(text), folded, "{text}");
        }
    }

    #[test]
    fn a_text_is_cut_at_all_that_is_no_letter() {
        assert_eq!(
            words("Don't pay 3.14% of tax_2026!"),
            ["don", "t", "pay", "3", "14", "of", "tax", "2026"]
        );
        assert_eq!(words("  Œuvre, L'ÉTÉ — x"), ["œuvre", "l", "ete", "x"]);
        assert!(words("... --- !").is_empty());
        // The vowel signs and the joiner of Devanagari are inside its words.
        assert_eq!(words("हिन्दी भाषा"), ["हिन्दी", "भाषा"]);
        assert_eq!(words("co\u{ad}operate"), ["cooperate"]);
        // One letter that is written out in several words, or with signs.
        assert_eq!(words("ﷺ"), ["صلى", "الله", "عليه", "وسلم"]);
        assert_eq!(words("⑴ ⒈tax ½"), ["1", "1", "tax", "1", "2"]);
    }

    #[test]
    fn scripts_without_spaces_are_cut_into_pairs() {
        assert_eq!(words("東京都"), ["東京", "京都"]);
        assert_eq!(words("税"), ["税"]);
        assert_eq!(words("2026年の税金.ods"), ["2026", "年の", "の税", "税金", "ods"]);
        assert_eq!(words("データ"), ["テー", "ータ"]);
        // A Thai letter is one with the vowel above it.
        assert_eq!(words("ภาษี"), ["ภา", "าษี"]);
    }

    #[test]
    fn each_word_is_where_it_was_made_from() {
        let text = "Für 東京都, ÉTÉ";
        let mut from = Vec::new();
        cut(text, |place, _| from.push(&text[place]));
        assert_eq!(from, ["Für", "東京", "京都", "ÉTÉ"]);
    }

    #[test]
    fn a_word_that_never_ends_counts_by_its_first_letters() {
        let long = words(&"a".repeat(5_000));
        assert_eq!((long.len(), long[0].len()), (1, 64));
        let long = words(&"é".repeat(5_000));
        assert_eq!((long.len(), long[0].len()), (1, 64));
        let long = words(&"д".repeat(5_000));
        assert_eq!((long.len(), long[0].len()), (1, 64));
    }
}
