// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How many words a text has, which the foot says of prose (drawing 03).

use dukui::TextDocument;

/// A text whose words were counted.
#[derive(Clone, Copy, Debug)]
pub struct Counted {
    of: u64,
    /// How many there are.
    pub words: usize,
}

impl Counted {
    /// Counts the words of `text`, which takes a while where it is long.
    #[must_use]
    pub fn of(text: &TextDocument) -> Counted {
        Counted { of: text.revision(), words: count(&text.to_string()) }
    }

    /// Whether it says how many `text` has as it is now.
    #[must_use]
    pub fn is_of(self, text: &TextDocument) -> bool {
        self.of == text.revision()
    }
}

/// How many words `text` has: what stands between spaces and holds a letter
/// or a digit. The tick in the box of a task is none.
fn count(text: &str) -> usize {
    text.split_whitespace().filter(|run| !matches!(*run, "[x]" | "[X]")).map(words_in).sum()
}

/// The words of `run`, which has no space in it. Where a script has none
/// between its words, as Chinese and Japanese, each sign counts.
fn words_in(run: &str) -> usize {
    let signs = run.chars().filter(|letter| is_sign(*letter)).count();
    let has_others = run.chars().any(|letter| letter.is_alphanumeric() && !is_sign(letter));
    signs + usize::from(has_others)
}

/// Whether `letter` is of Chinese or Japanese: a kana, the sign that makes one
/// long, an ideograph, or the sign that says one again.
fn is_sign(letter: char) -> bool {
    matches!(letter,
        '\u{3041}'..='\u{3096}' | '\u{30a1}'..='\u{30fa}' | 'ー' | '々' | '\u{3400}'..='\u{4dbf}'
        | '\u{4e00}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{323af}')
}

#[cfg(test)]
mod tests {
    use super::count;

    #[test]
    fn a_word_holds_a_letter_or_a_digit_and_stands_between_spaces() {
        for (text, words) in [
            ("", 0),
            ("  \n\n", 0),
            ("# Lake trip\n\n- [x] Duke's bed\n- [ ] A map, 2 of them\n", 9),
            ("| There | Back |\n|-------|------|\n", 2),
            ("One\u{a0}word and — another.", 4),
            ("Größe здесь", 2),
            ("湖に行く。 Duke too", 6),
            ("コーヒー 人々", 6),
        ] {
            assert_eq!(count(text), words, "{text:?}");
        }
    }
}
