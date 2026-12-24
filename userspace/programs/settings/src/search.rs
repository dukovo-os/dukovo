// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the search box finds, and the list by which the desktop's search
//! finds the pages.
//!
//! Every page and every row has words. A search finds what has each of its
//! own words in them, the pages first; a row that the computer does not
//! have is not found.
//!
//! The list for the desktop is `search.json`: `settings --search-list`
//! prints it, a test holds the file to that, and it is installed as
//! `/system/resources/settings/search.json`. It is one JSON list, in the
//! order of the tree, of a page's `id`, which `settings` takes, its `title`
//! and `group` to show, and the `words` of the page and its rows, with one
//! space between them.

use dukui::text::contains;
use dukui::{Text, t};
use serde_json::json;

use crate::pages::{PAGES, Page};
use crate::rows::Row;
use crate::store::Store;

/// The most characters of a search that are looked at. A person types far
/// fewer; what is pasted may be longer.
const ASKED_MOST: usize = 200;

/// Something that a search found.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Found {
    /// The ID of its page.
    pub(crate) page: &'static str,
    /// Its row there, for one.
    pub(crate) row: Option<&'static str>,
    /// What shows of it.
    pub(crate) title: String,
    /// The icon of the page's group.
    pub(crate) icon: &'static str,
}

/// `text` as a search reads it. The program has its words in American
/// English alone, which is what it shows.
fn read(text: &Text) -> String {
    text.in_english()
}

fn joined(words: impl IntoIterator<Item = Text>) -> String {
    words.into_iter().map(|words| read(&words)).collect::<Vec<_>>().join(" ")
}

/// Every word that finds `page` itself.
fn words_of(page: &Page) -> String {
    joined([(page.title)(), page.group.title(), (page.words)()])
}

/// What `asked` finds, the pages before the rows.
pub(crate) fn found(asked: &str, store: &Store) -> Vec<Found> {
    let asked: String = asked.chars().take(ASKED_MOST).collect();
    let asked: Vec<&str> = asked.split_whitespace().collect();
    if asked.is_empty() {
        return Vec::new();
    }
    let has = |words: &str| asked.iter().all(|word| contains(words, word));
    let pages = PAGES.iter().filter(|page| has(&words_of(page))).map(|page| Found {
        page: page.id,
        row: None,
        title: read(&(page.title)()),
        icon: page.group.icon(),
    });
    let rows = PAGES.iter().flat_map(|page| {
        let its = (page.rows)().into_iter().filter(|row| row.is_there(store));
        its.filter(|row| has(&joined(row.found_by()))).filter_map(|row| found_row(page, &row))
    });
    pages.chain(rows).collect()
}

fn found_row(page: &Page, row: &Row) -> Option<Found> {
    let title = t!("found-row", row = row.title()?, page = (page.title)());
    Some(Found { page: page.id, row: row.name(), title: read(&title), icon: page.group.icon() })
}

/// The list for the desktop's search, as `search.json` has it.
#[must_use]
pub fn list() -> String {
    let page = |page: &Page| {
        let rows = (page.rows)().iter().flat_map(Row::found_by).collect::<Vec<_>>();
        let words = joined([(page.words)()].into_iter().chain(rows));
        json!({
            "id": page.id,
            "title": read(&(page.title)()),
            "group": read(&page.group.title()),
            "words": words.split_whitespace().collect::<Vec<_>>().join(" "),
        })
    };
    format!("{:#}\n", serde_json::Value::from_iter(PAGES.iter().map(page)))
}
