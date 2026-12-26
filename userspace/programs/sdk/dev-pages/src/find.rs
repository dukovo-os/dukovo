// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which pages a few words find, and in which order.
//!
//! A page is found when it has every word asked for, or a word that begins
//! with it. Each word counts for the best place it stands in, and a page
//! whose name is all that was typed comes before every other.

use crate::{Index, Page, telling_words, words};

/// How many pages a search answers with at most.
const MOST: usize = 12;

/// How many pages are offered when nothing has the words.
const OFFERED: usize = 3;

/// What a search found.
#[derive(Debug, PartialEq, Eq)]
pub enum Found<'a> {
    /// The pages that have the words, the best first.
    Pages(Vec<&'a Page>),
    /// None has them; these are named most like it.
    Nothing(Vec<&'a Page>),
}

/// What a word counts for when it is a whole word of a place, and when a
/// word of that place only begins with it.
struct Weight {
    whole: u32,
    begun: u32,
}

const TITLE: Weight = Weight { whole: 60, begun: 40 };
const NAME: Weight = Weight { whole: 36, begun: 24 };
const HEADING: Weight = Weight { whole: 16, begun: 10 };
const SUMMARY: Weight = Weight { whole: 8, begun: 5 };
const TEXT: Weight = Weight { whole: 4, begun: 2 };

/// What a page counts for beside its words when its name, or another name
/// of it, is all that was typed.
const IS_THE_TITLE: u32 = 1000;
const IS_A_NAME: u32 = 500;

impl Page {
    /// Whether `typed` is all of its title or of another name of it, as the
    /// order of [`Index::find`] has it.
    #[must_use]
    pub fn is_named(&self, typed: &str) -> bool {
        let asked = telling_words(typed);
        !asked.is_empty() && (self.has_title(&asked) || self.has_name(&asked))
    }

    fn has_title(&self, asked: &[String]) -> bool {
        telling_words(&self.title) == asked
    }

    fn has_name(&self, asked: &[String]) -> bool {
        self.names.iter().any(|name| telling_words(name) == asked)
    }
}

impl Index {
    /// The pages that `typed` finds.
    #[must_use]
    pub fn find(&self, typed: &str) -> Found<'_> {
        let asked = telling_words(typed);
        if asked.is_empty() {
            return Found::Pages(Vec::new());
        }
        let mut found: Vec<(u32, &Page)> =
            self.pages.iter().filter_map(|page| Some((score(page, &asked)?, page))).collect();
        if found.is_empty() {
            return Found::Nothing(self.nearest(&asked.join(" ")));
        }
        // Equal pages stay in the site's order.
        found.sort_by_key(|(score, page)| (std::cmp::Reverse(*score), page.title.chars().count()));
        Found::Pages(found.into_iter().take(MOST).map(|(_, page)| page).collect())
    }

    /// The pages whose title or other name takes the fewest changes to
    /// become `typed`.
    fn nearest(&self, typed: &str) -> Vec<&Page> {
        let far = |page: &Page| {
            let names = page.names.iter().chain([&page.title]);
            names.map(|name| distance(typed, &name.to_lowercase())).min().unwrap_or(usize::MAX)
        };
        let mut pages: Vec<(usize, &Page)> =
            self.pages.iter().map(|page| (far(page), page)).collect();
        pages.sort_by_key(|(far, _)| *far);
        pages.into_iter().take(OFFERED).map(|(_, page)| page).collect()
    }
}

/// What a page counts for, or nothing when it lacks a word.
fn score(page: &Page, asked: &[String]) -> Option<u32> {
    let names = page.names.join(" ");
    let mut score = 0;
    for word in asked {
        score += [
            (&page.title, TITLE),
            (&names, NAME),
            (&page.headings, HEADING),
            (&page.summary, SUMMARY),
            (&page.words, TEXT),
        ]
        .into_iter()
        .filter_map(|(place, weight)| weight_in(place, word, &weight))
        .max()?;
    }
    if page.has_title(asked) {
        score += IS_THE_TITLE;
    } else if page.has_name(asked) {
        score += IS_A_NAME;
    }
    Some(score)
}

fn weight_in(place: &str, word: &str, weight: &Weight) -> Option<u32> {
    let mut best = None;
    for candidate in words(place) {
        if candidate == word {
            return Some(weight.whole);
        }
        if candidate.starts_with(word) {
            best = Some(weight.begun);
        }
    }
    best
}

/// How many letters must be added, taken away or changed to make `a` of
/// `b`.
#[must_use]
pub fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.chars().enumerate() {
        let mut above_left = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let changed = above_left + usize::from(x != *y);
            above_left = row[j + 1];
            row[j + 1] = changed.min(above_left + 1).min(row[j] + 1);
        }
    }
    row[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(title: &str, names: &[&str], summary: &str, text: &str) -> Page {
        Page {
            title: title.into(),
            names: names.iter().map(|name| (*name).to_string()).collect(),
            summary: summary.into(),
            words: text.into(),
            ..Page::default()
        }
    }

    fn index() -> Index {
        Index {
            pages: vec![
                page(
                    "Commands and menus",
                    &[],
                    "Everything a person can do",
                    "button shortcut undo",
                ),
                page("menu_button", &["PopupButton"], "A button that opens a menu", "press"),
                page("button", &["Button", "primary", "badge"], "Sends its command", "press"),
                page("Lists", &[], "Rows, and what is chosen", "selection"),
            ],
        }
    }

    fn titles(found: &Found) -> Vec<String> {
        let (Found::Pages(pages) | Found::Nothing(pages)) = found;
        pages.iter().map(|page| page.title.clone()).collect()
    }

    #[test]
    fn a_name_typed_whole_comes_first() {
        let index = index();
        assert_eq!(titles(&index.find("Button")), ["button", "menu_button", "Commands and menus"]);
        assert_eq!(titles(&index.find("menu button"))[0], "menu_button");
        assert_eq!(titles(&index.find("primary")), ["button"]);
        assert_eq!(titles(&index.find("menus and commands")), ["Commands and menus"]);
    }

    #[test]
    fn a_page_is_named_by_its_title_or_another_name_and_by_no_part_of_them() {
        let index = index();
        let [commands, menu_button, button, _] = &index.pages[..] else { unreachable!() };
        assert!(commands.is_named("Commands and Menus") && commands.is_named("commands menus"));
        assert!(menu_button.is_named("menu button") && button.is_named("primary"));
        assert!(!menu_button.is_named("button") && !commands.is_named("commands"));
        assert!(!button.is_named("") && !button.is_named("..."));
    }

    #[test]
    fn a_page_needs_every_word_or_its_beginning() {
        let index = index();
        assert_eq!(titles(&index.find("com men")), ["Commands and menus"]);
        assert_eq!(titles(&index.find("how to undo")), ["Commands and menus"]);
        assert_eq!(titles(&index.find("command select")).len(), OFFERED);
        assert_eq!(index.find("  "), Found::Pages(Vec::new()));
    }

    #[test]
    fn nothing_found_offers_the_nearest_names() {
        let index = index();
        let found = index.find("buttom");
        assert!(matches!(found, Found::Nothing(_)));
        assert_eq!(titles(&found)[0], "button");
        assert_eq!(titles(&found).len(), OFFERED);
    }

    #[test]
    fn counts_the_changes_between_two_words() {
        assert_eq!(distance("", "abc"), 3);
        assert_eq!(distance("button", "button"), 0);
        assert_eq!(distance("buton", "button"), 1);
        assert_eq!(distance("bottom", "button"), 2);
    }
}
