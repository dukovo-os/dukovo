// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The search over all pages, for people who ask in their own words.
//!
//! Each word counts for the pages that have it, the more the fewer pages
//! have it and the more it says about them (`make` weighs them). A word
//! that no page has counts for the words it was meant to be: one it is a
//! form of ("files"), then one that is a letter or two from it. No page needs
//! to have all words, since a question has words that its answer has not.

use std::collections::HashMap;

use crate::{Pack, Page, words};

/// The most words of a search that count.
const MOST_WORDS: usize = 16;

/// Words that a question has and a page's subject has not.
const EVERYDAY: &[&str] = &[
    "a", "about", "again", "all", "am", "an", "and", "any", "are", "as", "at", "be", "but", "by",
    "can", "could", "did", "do", "does", "for", "from", "had", "has", "have", "how", "i", "if",
    "in", "is", "it", "its", "just", "like", "m", "me", "my", "need", "of", "on", "or", "please",
    "s", "should", "so", "some", "t", "than", "that", "the", "their", "then", "there", "these",
    "this", "to", "ve", "want", "was", "were", "what", "when", "where", "which", "who", "why",
    "will", "with", "would", "you", "your",
];

/// How much a word counts for a page, by how it is there: itself, in another
/// form, as the beginning of a word, or with a letter that is wrong.
const ITSELF: f32 = 4.0;
const FORM: f32 = 3.0;
const BEGINS: f32 = 1.5;
const MISTYPED: f32 = 1.5;

/// What the manual of another program than the system's own counts, unless
/// the program is asked for by its name: hundreds of them say "file", "back"
/// and "password" of something else than the person means.
const OF_ANOTHER: f32 = 0.4;

/// The endings that make another form of an English word.
const ENDINGS: &[&str] = &["ing", "es", "ed", "er", "s", "d", "e"];

impl Pack {
    /// The pages for the question or the words `asked`, the best first.
    /// Words such as "how" and "the" count only where there are no others.
    #[must_use]
    pub fn search(&self, asked: &str, most: usize) -> Vec<&Page> {
        let mut wanted: Vec<String> = words(asked).take(MOST_WORDS).collect();
        if wanted.iter().any(|word| !EVERYDAY.contains(&word.as_str())) {
            wanted.retain(|word| !EVERYDAY.contains(&word.as_str()));
        }
        // For each page, how many of the words it has and what they say.
        let mut found: HashMap<u32, (u16, f32)> = HashMap::new();
        for word in &wanted {
            for (page, score) in self.pages_with(word) {
                let (count, sum) = found.entry(page).or_default();
                *count += 1;
                *sum += score;
            }
        }
        let best = found.values().map(|(count, _)| *count).max().unwrap_or(0);
        let mut found: Vec<(u32, f32)> = found
            .into_iter()
            .filter(|(_, (count, _))| count * 2 >= best)
            .map(|(page, (count, sum))| {
                (page, sum * f32::from(count) * self.meant_by(page, &wanted))
            })
            .collect();
        found.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        let page = |(at, _): (u32, f32)| self.index.pages.get(at as usize);
        found.into_iter().filter_map(page).take(most).collect()
    }

    /// How much of what the page `at` counts is left, as what it is about is
    /// what the words `wanted` mean.
    fn meant_by(&self, at: u32, wanted: &[String]) -> f32 {
        let Some(page) = self.index.pages.get(at as usize) else { return 0.0 };
        let named = || words(&page.id).next().is_some_and(|name| wanted.contains(&name));
        if page.of_another && !named() { OF_ANOTHER } else { 1.0 }
    }

    /// The pages that `word` counts for, and how much for each.
    fn pages_with(&self, word: &str) -> HashMap<u32, f32> {
        let mut pages = HashMap::new();
        self.add_beginning(&mut pages, word, ITSELF);
        // "deleted" and "deleting" are both forms of what begins "delet".
        for ending in ENDINGS {
            if let Some(stem) = word.strip_suffix(ending).filter(|stem| stem.len() >= 3) {
                self.add_forms(&mut pages, stem);
                break;
            }
        }
        if pages.is_empty() {
            let far = match word.chars().count() {
                0..=3 => return pages,
                4..=7 => 1,
                _ => 2,
            };
            let known = self.index.words.keys().filter(|known| is_near(word, known, far));
            let near: Vec<&String> = known.collect();
            for known in near {
                self.add(&mut pages, known, MISTYPED);
            }
        }
        pages
    }

    /// Adds the pages with `word`, which counts `times`, and those with a word
    /// that begins with it.
    fn add_beginning(&self, pages: &mut HashMap<u32, f32>, word: &str, times: f32) {
        let begins = self.index.words.range(word.to_owned()..);
        for (known, _) in begins.take_while(|(known, _)| known.starts_with(word)) {
            // What is little longer is a form of the word: "file", "files".
            let times = match known.len() - word.len() {
                0 => times,
                1..=3 => times.min(FORM),
                _ => BEGINS,
            };
            self.add(pages, known, times);
        }
    }

    /// Adds the pages with a form of the word whose letters without its
    /// ending are `stem`. "Filter" begins as "file" does and is another word.
    fn add_forms(&self, pages: &mut HashMap<u32, f32>, stem: &str) {
        let begins = self.index.words.range(stem.to_owned()..);
        for (known, _) in begins.take_while(|(known, _)| known.starts_with(stem)) {
            let ending = &known[stem.len()..];
            let is_form = ending.is_empty() || ENDINGS.contains(&ending) || ending == "ion";
            self.add(pages, known, if is_form { FORM } else { BEGINS });
        }
    }

    fn add(&self, pages: &mut HashMap<u32, f32>, known: &str, times: f32) {
        let Some(having) = self.index.words.get(known) else { return };
        let all = self.index.pages.len().max(1) as f32;
        let rare = 1.0 + (all / having.len().max(1) as f32).log2();
        for &(page, weight) in having {
            let score = pages.entry(page).or_insert(0.0);
            *score = score.max(f32::from(weight) * times * rare);
        }
    }
}

/// Whether `known` can be made of `typed` by adding, leaving out, changing or
/// swapping at most `far` letters.
fn is_near(typed: &str, known: &str, far: usize) -> bool {
    const MOST: usize = 40;
    if typed.len().abs_diff(known.len()) > far {
        return false;
    }
    let (typed, known) = (typed.as_bytes(), known.as_bytes());
    if known.len() >= MOST {
        return false;
    }
    // The three last rows of the usual table, over bytes: a letter of more
    // than one byte that is wrong counts as more than one.
    let mut rows = [[0_usize; MOST]; 3];
    for (at, cell) in rows[0].iter_mut().enumerate() {
        *cell = at;
    }
    for (at, letter) in typed.iter().enumerate() {
        let mut row = [0; MOST];
        row[0] = at + 1;
        let mut least = row[0];
        for (other, its) in known.iter().enumerate() {
            let same = usize::from(letter != its);
            let mut cost = (rows[0][other] + same).min(rows[0][other + 1] + 1).min(row[other] + 1);
            let swapped =
                at > 0 && other > 0 && known[other - 1] == *letter && typed[at - 1] == *its;
            if swapped {
                cost = cost.min(rows[1][other - 1] + 1);
            }
            row[other + 1] = cost;
            least = least.min(cost);
        }
        if least > far {
            return false;
        }
        rows = [row, rows[0], rows[1]];
    }
    rows[0][known.len()] <= far
}

#[cfg(test)]
mod tests {
    use super::is_near;

    #[test]
    fn a_word_is_near_one_with_a_letter_more_less_other_or_swapped() {
        for typed in ["walpaper", "wallpapper", "wallpaber", "wallpaepr", "qallpaper", "wallpape"] {
            assert!(is_near(typed, "wallpaper", 1), "{typed}");
        }
        assert!(!is_near("walpapre", "wallpaper", 1));
        assert!(is_near("walpapre", "wallpaper", 2));
        assert!(!is_near("", "wallpaper", 2) && is_near("ab", "", 2));
        assert!(!is_near("wall", &"w".repeat(80), 2));
    }
}
