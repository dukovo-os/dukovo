// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! "Choose by name...": which names a pattern fits.

use crate::Language;

/// A pattern as somebody typed it. Capitals and marks on letters make no
/// difference.
pub(super) struct Pattern<'a> {
    language: &'a Language,
    letters: Vec<char>,
    /// Whether it is for the whole name, which one with a `*` or a `?` is,
    /// and not for a part of it.
    whole: bool,
}

impl<'a> Pattern<'a> {
    pub(super) fn new(typed: &str, language: &'a Language) -> Pattern<'a> {
        let letters: Vec<char> = language.fold(typed.trim()).chars().collect();
        let whole = letters.iter().any(|letter| matches!(letter, '*' | '?'));
        Pattern { language, letters, whole }
    }

    /// Whether it fits `name`. An empty one fits none.
    pub(super) fn fits(&self, name: &str) -> bool {
        let name: Vec<char> = self.language.fold(name).chars().collect();
        if self.letters.is_empty() {
            return false;
        }
        if !self.whole {
            return name.windows(self.letters.len()).any(|part| part == self.letters);
        }
        self.fits_whole(&name)
    }

    /// Goes along the name once, back to the last `*` where it does not go
    /// on: at most the length of the one by that of the other in steps.
    fn fits_whole(&self, name: &[char]) -> bool {
        let (mut at, mut in_name) = (0, 0);
        // Where the last `*` was, and how much of the name it stands for.
        let mut star = None;
        while in_name < name.len() {
            match self.letters.get(at) {
                Some('*') => {
                    star = Some((at, in_name));
                    at += 1;
                }
                Some(&letter) if letter == '?' || letter == name[in_name] => {
                    at += 1;
                    in_name += 1;
                }
                _ => {
                    let Some((star_at, held)) = star else { return false };
                    star = Some((star_at, held + 1));
                    at = star_at + 1;
                    in_name = held + 1;
                }
            }
        }
        self.letters[at..].iter().all(|&letter| letter == '*')
    }
}

#[cfg(test)]
mod tests {
    use super::Pattern;
    use crate::Language;

    #[test]
    fn a_pattern_fits_the_whole_name_and_a_word_a_part_of_it() {
        let language = Language::new("en-US");
        let fits = |typed: &str, name: &str| Pattern::new(typed, &language).fits(name);
        assert!(fits("*.jpg", "Sea.JPG"));
        assert!(!fits("*.jpg", "sea.jpg.part"));
        assert!(fits("page ?.odt", "Page 7.odt"));
        assert!(!fits("page ?.odt", "Page 12.odt"));
        assert!(fits("*a*b*", "xxabyyb"), "it goes back to the last star");
        assert!(!fits("*a*b", "xxabyy"));
        assert!(fits("resume", "Résumé 2026.pdf"));
        assert!(!fits("", "a") && !fits("  ", "a"));
        assert!(fits("*", ""));
        // A pattern of many stars takes no longer than the name is long.
        assert!(!fits(&"*a".repeat(200), &"b".repeat(200)));
    }
}
