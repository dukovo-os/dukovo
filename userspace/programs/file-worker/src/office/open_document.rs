// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! OpenDocument (ISO 26300): texts, sheets, presentations and drawings, all
//! in `content.xml`, with what they say of themselves in `meta.xml`.

use std::collections::HashMap;

use file_work::inside::{Nothing, What};

use super::xml::{Element, Node, Xml};
use super::{Meta, Page, part, shown};
use crate::archives::zip::Zip;

/// The most styles of a document that are kept.
const STYLES_MOST: usize = 10_000;
/// The most spaces one element stands for.
const SPACES_MOST: usize = 100;

pub fn read(zip: &Zip, page: &mut Page) -> Result<Meta, Nothing> {
    let content = part(zip, "content.xml")?.ok_or(Nothing::Damaged)?;
    text(&content, page);
    Ok(meta(zip))
}

fn meta(zip: &Zip) -> Meta {
    let mut meta = Meta::default();
    let Ok(Some(part)) = part(zip, "meta.xml") else { return meta };
    let mut xml = Xml::new(&part);
    while let Some(node) = xml.next() {
        let Node::Open(element) = node else { continue };
        match element.name.as_slice() {
            b"title" => meta.title = shown(&xml.text()),
            // Who wrote it first, where it says; `creator` wrote it last.
            b"initial-creator" => meta.author = shown(&xml.text()),
            b"creator" if meta.author.is_none() => meta.author = shown(&xml.text()),
            b"document-statistic" => {
                let pages = element.get("page-count").and_then(|pages| pages.parse().ok());
                meta.pages = pages.filter(|&pages| pages > 0);
            }
            _ => {}
        }
    }
    meta
}

/// What the text of a style's looks like.
fn looks(element: &Element) -> Option<What> {
    if element.get("font-weight") == Some("bold") {
        Some(What::Strong)
    } else {
        (element.get("font-style") == Some("italic")).then_some(What::Emphasis)
    }
}

fn text(content: &[u8], page: &mut Page) {
    let mut xml = Xml::new(content);
    let mut styles: HashMap<String, What> = HashMap::new();
    let mut style = String::new();
    // What each open paragraph or span looks like.
    let mut looking: Vec<Option<What>> = Vec::new();
    // In how many paragraphs and cells the text is.
    let (mut paragraphs, mut cells) = (0usize, 0usize);
    // Tabs that are due before the next words of a row.
    let mut tabs = 0usize;
    while !page.is_full() {
        let Some(node) = xml.next() else { break };
        match node {
            Node::Open(element) => match element.name.as_slice() {
                b"style" => element.get("name").unwrap_or_default().clone_into(&mut style),
                b"text-properties" => {
                    if let Some(what) = looks(&element).filter(|_| styles.len() < STYLES_MOST) {
                        styles.insert(style.clone(), what);
                    }
                }
                b"p" | b"h" | b"span" => {
                    paragraphs += usize::from(element.name != b"span");
                    let its = element.get("style-name").and_then(|name| styles.get(name));
                    let around = looking.last().copied().flatten();
                    let heading = (element.name == b"h").then_some(What::Heading);
                    looking.push(
                        heading
                            .or(around.filter(|&what| what == What::Heading))
                            .or(its.copied())
                            .or(around),
                    );
                }
                b"table-row" => tabs = 0,
                b"table-cell" => cells += 1,
                b"tab" => page.tab(),
                b"line-break" => page.end_line(),
                b"s" => {
                    let count = element.get("c").and_then(|count| count.parse().ok()).unwrap_or(1);
                    page.push(&" ".repeat(SPACES_MOST.min(count)), None);
                }
                // Remarks, and what was deleted.
                b"annotation" | b"tracked-changes" => xml.skip(),
                _ => {}
            },
            Node::Close(name) => match name.as_slice() {
                b"span" => {
                    looking.pop();
                }
                b"p" | b"h" => {
                    looking.pop();
                    paragraphs = paragraphs.saturating_sub(1);
                    if cells == 0 {
                        page.end_line();
                    }
                }
                b"table-cell" => {
                    cells = cells.saturating_sub(1);
                    tabs = tabs.saturating_add(1);
                }
                b"table-row" => page.end_line(),
                _ => {}
            },
            Node::Text(words) if paragraphs > 0 => {
                // No sheet is wider, and empty cells at its end say nothing.
                for _ in 0..tabs.min(1024) {
                    page.tab();
                }
                tabs = 0;
                page.push(&words, looking.last().copied().flatten());
            }
            Node::Text(_) => {}
        }
    }
}
