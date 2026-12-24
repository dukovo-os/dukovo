// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pages of developer.dukovo.org as a list that can be searched
//! (ADR 1254).
//!
//! `ob docs developer` makes the [`Index`] and writes it beside the pages as
//! a script, `search-index.js`, which a page opened from the disk may load
//! where it may not fetch a file. `dukovo docs` and `dukovo mcp` read the same file
//! from the SDK's package `dev`. The search box of the site finds and orders
//! pages by the same rules in `docs/developer/site/site.js`; `ob docs
//! developer --check` asks both the same questions.

#![forbid(unsafe_code)]

mod find;

use std::fmt;

use serde_json::Value;

pub use find::{Found, distance};

/// The file of the index, at the top of a release's pages.
pub const FILE: &str = "search-index.js";

/// The folder of a release's pages in the SDK's package `dev`.
pub const FOLDER: &str = "docs";

/// What stands before and after the JSON in [`FILE`].
const OPEN: &str = "var PAGES = ";
const CLOSE: &str = ";\n";

/// One page.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Page {
    /// Its name, such as `button` or `Commands and menus`.
    pub title: String,
    /// What it is, such as `Guide` or `Function`.
    pub kind: String,
    /// Its address from the top of the release's pages, without `.html` or
    /// `.md`.
    pub path: String,
    /// A sentence of it.
    pub summary: String,
    /// Other names it is found by, such as the options of a widget.
    pub names: Vec<String>,
    /// The words of its headings, each once.
    pub headings: String,
    /// The other words of its text, each once.
    pub words: String,
}

/// Every page of a release.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Index {
    /// The pages, in the site's order.
    pub pages: Vec<Page>,
}

/// A file that is not an index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unreadable(String);

impl fmt::Display for Unreadable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the index of the pages cannot be read: {}", self.0)
    }
}

impl std::error::Error for Unreadable {}

impl Index {
    /// Reads the text of [`FILE`].
    ///
    /// # Errors
    ///
    /// If it is not an index.
    pub fn read(text: &str) -> Result<Index, Unreadable> {
        let json = text
            .trim_end()
            .strip_suffix(CLOSE.trim_end())
            .and_then(|text| Some(text.split_once(OPEN)?.1))
            .ok_or_else(|| Unreadable("it holds no list of pages".into()))?;
        let rows: Vec<Value> =
            serde_json::from_str(json).map_err(|error| Unreadable(error.to_string()))?;
        let pages = rows.iter().map(page).collect::<Option<_>>();
        pages
            .map(|pages| Index { pages })
            .ok_or_else(|| Unreadable("a page of the list lacks a part".into()))
    }

    /// The text of [`FILE`]: one line for each page.
    #[must_use]
    pub fn write(&self) -> String {
        let rows: Vec<String> = self
            .pages
            .iter()
            .map(|page| {
                Value::from(vec![
                    Value::from(page.title.as_str()),
                    Value::from(page.kind.as_str()),
                    Value::from(page.path.as_str()),
                    Value::from(page.summary.as_str()),
                    Value::from(page.names.clone()),
                    Value::from(page.headings.as_str()),
                    Value::from(page.words.as_str()),
                ])
                .to_string()
            })
            .collect();
        format!("{OPEN}[\n{}\n]{CLOSE}", rows.join(",\n"))
    }
}

/// A page from its row of the list.
fn page(row: &Value) -> Option<Page> {
    let text = |at: usize| Some(row.get(at)?.as_str()?.to_string());
    let names = row.get(4)?.as_array()?.iter().map(|name| Some(name.as_str()?.to_string()));
    Some(Page {
        title: text(0)?,
        kind: text(1)?,
        path: text(2)?,
        summary: text(3)?,
        names: names.collect::<Option<_>>()?,
        headings: text(5)?,
        words: text(6)?,
    })
}

/// Words that say nothing of what is looked for, in "how to save a file".
const COMMON: &[&str] = &[
    "a", "an", "and", "are", "as", "at", "be", "by", "can", "do", "does", "for", "from", "how",
    "i", "in", "is", "it", "its", "my", "of", "on", "or", "that", "the", "this", "to", "what",
    "when", "with", "you", "your",
];

/// The words of `text` that a search looks for: without the common ones,
/// unless it has no other. A name of code such as `layout_of` keeps its own.
#[must_use]
pub fn telling_words(text: &str) -> Vec<String> {
    let telling: Vec<String> = text
        .split_whitespace()
        .flat_map(|part| {
            let is_name = part.contains('_');
            words(part).filter(move |word| is_name || !COMMON.contains(&word.as_str()))
        })
        .collect();
    if telling.is_empty() { words(text).collect() } else { telling }
}

/// The words of `text`, in small letters: runs of letters and digits, so
/// that `menu_button` is found by "menu button".
pub fn words(text: &str) -> impl Iterator<Item = String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_index_reads_back_as_written() {
        let index = Index {
            pages: vec![Page {
                title: "button".into(),
                kind: "Function".into(),
                path: "reference/button".into(),
                summary: "A \"button\" that sends </script>".into(),
                names: vec!["primary".into(), "Button".into()],
                headings: "options".into(),
                words: "sends pressed".into(),
            }],
        };
        assert_eq!(Index::read(&index.write()), Ok(index));
        assert_eq!(Index::read(&Index::default().write()), Ok(Index::default()));
    }

    #[test]
    fn common_words_are_left_out_but_not_of_a_name() {
        assert_eq!(telling_words("how to save a file"), ["save", "file"]);
        assert_eq!(telling_words("the layout_of a window"), ["layout", "of", "window"]);
        assert_eq!(telling_words("what is it"), ["what", "is", "it"]);
    }

    #[test]
    fn says_what_is_wrong_with_another_file() {
        assert!(Index::read("<html>").unwrap_err().to_string().contains("no list of pages"));
        assert!(Index::read("var PAGES = [[1]];\n").unwrap_err().to_string().contains("lacks"));
        assert!(Index::read("var PAGES = [;\n").is_err());
    }
}
