// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where the names of the reference are explained and used: a page of the
//! reference ends with the guides, the design pages and the samples that
//! have its name, so that a reader who came from a search finds the text
//! around it.

use std::collections::BTreeMap;

use pulldown_cmark::{Event, Parser, Tag, TagEnd};

use super::Page;
use super::page::{item_address, split_place};

/// How many pages of each kind a name's page lists.
const MOST: usize = 5;

/// What the lists are called, with the first folder of their pages.
const LISTS: [(&str, &[&str]); 3] = [
    ("Guides", &["guides", "start", "learn", "answers"]),
    ("Design", &["design"]),
    ("Samples", &["samples"]),
];

/// Ends each page of the reference with the pages that have its name. The
/// one that has it most often comes first.
pub fn note(pages: &mut [Page], items: &BTreeMap<String, String>) {
    // For each page of the reference: how often each other page names it.
    let mut found: BTreeMap<String, BTreeMap<usize, usize>> = BTreeMap::new();
    for (at, page) in pages.iter().enumerate() {
        if LISTS.iter().any(|(_, folders)| folders.contains(&folder(page))) {
            for name in names(page) {
                if let Some(address) = item_address(&name, items) {
                    let counts = found.entry(split_place(address).0.to_string()).or_default();
                    *counts.entry(at).or_default() += 1;
                }
            }
        }
    }
    let lists: Vec<(String, String)> = found
        .into_iter()
        .map(|(path, counts)| {
            let mut order: Vec<(usize, usize)> = counts.into_iter().collect();
            order.sort_by_key(|(at, count)| (std::cmp::Reverse(*count), *at));
            let order: Vec<&Page> = order.iter().map(|(at, _)| &pages[*at]).collect();
            (path, listed(&order))
        })
        .collect();
    for (path, list) in lists {
        if let Some(page) = pages.iter_mut().find(|page| page.path == path) {
            page.text = format!("{}\n\n## Read more\n\n{list}", page.text.trim_end());
        }
    }
}

fn listed(pages: &[&Page]) -> String {
    let mut out = String::new();
    for (words, folders) in LISTS {
        let links: Vec<String> = pages
            .iter()
            .filter(|page| folders.contains(&folder(page)))
            .take(MOST)
            .map(|page| format!("[{}](page:{})", page.title, page.path))
            .collect();
        if !links.is_empty() {
            out.push_str(&format!("{words}: {}.\n\n", links.join(", ")));
        }
    }
    out
}

fn folder(page: &Page) -> &str {
    page.path.split('/').next().unwrap_or_default()
}

/// The names of code that a page has: those in its text, and in its code
/// each that is called, as `button(..)`, `row![..]` and `Window::new(..)` are.
fn names(page: &Page) -> Vec<String> {
    let mut names = Vec::new();
    let mut in_code = false;
    for event in Parser::new(&page.text) {
        match event {
            Event::Start(Tag::CodeBlock(_)) => in_code = true,
            Event::End(TagEnd::CodeBlock) => in_code = false,
            Event::Code(name) => names.push(name.to_string()),
            Event::Text(code) if in_code => names.extend(called(&code)),
            _ => {}
        }
    }
    names
}

/// The names that a piece of code calls.
fn called(code: &str) -> Vec<String> {
    let is_name = |letter: char| letter.is_alphanumeric() || matches!(letter, '_' | ':' | '.');
    let mut names = Vec::new();
    for (at, mark) in code.match_indices(['(', '!']) {
        let begin = code[..at]
            .rfind(|letter| !is_name(letter))
            .map_or(0, |at| at + code[at..].chars().next().map_or(1, char::len_utf8));
        let name = &code[begin..at];
        // A function that the code itself has is not the SDK's.
        if name.is_empty() || code[..begin].ends_with("fn ") {
            continue;
        }
        names.push(if mark == "!" { format!("{name}!") } else { name.to_string() });
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_what_code_calls_and_not_what_it_makes() {
        assert_eq!(
            called("fn text(a: u8) { row![button(A::B), cx.notify(n), x.width(y)] }"),
            ["row!", "button", "cx.notify", "x.width"]
        );
    }

    #[test]
    fn a_name_s_page_lists_the_pages_that_have_it() {
        let page = |path: &str, text: &str| {
            let mut page = Page::new(path.into(), path.to_uppercase(), "Guide", "Guides");
            page.text = text.into();
            page
        };
        let mut pages = [
            page("reference/widgets/button", "A button."),
            page("guides/a", "`button`"),
            page("guides/b", "`button` and `button(..)`"),
            page("samples/c", "```rust\nbutton(A)\n```"),
        ];
        let items = BTreeMap::from([("button".into(), "reference/widgets/button".into())]);
        note(&mut pages, &items);
        assert_eq!(
            pages[0].text.trim_end(),
            "A button.\n\n## Read more\n\nGuides: [GUIDES/B](page:guides/b), \
             [GUIDES/A](page:guides/a).\n\nSamples: [SAMPLES/C](page:samples/c)."
        );
        assert_eq!(pages[1].text, "`button`");
    }
}
