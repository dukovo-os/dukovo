// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pages as the window shows them: each as the kit's text to read, the
//! lists of a topic and of a search among them. A long list is laid out only
//! where it is in view, and Tab goes through its links.

use dukui::rich::{ListMark, RichText, StyledText};
use help_pack::{Kind, Pack, Page, Topic};

/// The most pages that a search shows.
const MOST_FOUND: usize = 50;

/// The list of the pages of `topic`.
pub fn topic(pack: &Pack, topic: Topic) -> RichText {
    let listed = |page: &&Page| match topic {
        // The first page has what people ask for, from every topic.
        Topic::Start => page.kind == Kind::Answer || page.topic == Topic::Start,
        _ => page.topic == topic,
    };
    list(pack.pages().iter().filter(listed))
}

/// What a search for `asked` found.
pub fn found(pack: &Pack, asked: &str) -> RichText {
    list(pack.search(asked, MOST_FOUND).into_iter())
}

fn list<'a>(pages: impl Iterator<Item = &'a Page>) -> RichText {
    pages.fold(RichText::builder(), |text, page| text.item(ListMark::Bullet, line(page))).build()
}

/// The link of a page in a list, with what it is about.
fn line(page: &Page) -> StyledText {
    let line = StyledText::new().link(&page.title, format!("page:{}", page.id));
    if page.summary.is_empty() { line } else { line.plain(" \u{2013} ").plain(&page.summary) }
}

/// The text of the page, cut after its first paragraph, where the line with
/// its button stands.
pub fn parts(markdown: &str) -> (RichText, RichText) {
    let cut = markdown.match_indices("\n\n").nth(1).map_or(markdown.len(), |(at, _)| at);
    let (first, rest) = markdown.split_at(cut);
    (RichText::from_markdown(first), RichText::from_markdown(rest))
}
