// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! EPUB books (W3C's EPUB 3, and 2): `container.xml` names the package file,
//! which lists the book's files, the order they are read in (the spine),
//! its title, its author and its cover.

use file_work::inside::{Nothing, What};

use super::xml::{Node, Xml};
use super::{Meta, Page, part, shown};
use crate::archives::zip::Zip;

/// The most files of a book that are kept.
const ITEMS_MOST: usize = 10_000;

/// A file of the book.
struct Item {
    id: String,
    /// Its name in the ZIP file.
    name: String,
    is_cover: bool,
}

#[derive(Default)]
struct Book {
    meta: Meta,
    items: Vec<Item>,
    spine: Vec<String>,
    /// How EPUB 2 names the cover's item.
    cover: Option<String>,
}

/// `href` from the folder of `base`, without its place in the file and with
/// its escapes undone.
fn resolved(base: &str, href: &str) -> String {
    let href = href.split('#').next().unwrap_or_default();
    let mut bytes = Vec::new();
    let mut rest = href.as_bytes();
    while let Some((&byte, after)) = rest.split_first() {
        let escaped = after.get(..2).filter(|_| byte == b'%');
        let escaped = escaped.and_then(|two| str::from_utf8(two).ok());
        let escaped = escaped.and_then(|two| u8::from_str_radix(two, 16).ok());
        bytes.push(escaped.unwrap_or(byte));
        rest = if escaped.is_some() { &after[2..] } else { after };
    }
    let mut names: Vec<&str> = base.split('/').collect();
    names.pop();
    let href = String::from_utf8_lossy(&bytes);
    for name in href.split('/') {
        match name {
            ".." => {
                names.pop();
            }
            "." | "" => {}
            name => names.push(name),
        }
    }
    names.join("/")
}

fn book(zip: &Zip) -> Result<Book, Nothing> {
    let container = part(zip, "META-INF/container.xml")?.ok_or(Nothing::Damaged)?;
    let mut xml = Xml::new(&container);
    let mut package = None;
    while let Some(node) = xml.next() {
        if let Node::Open(element) = node
            && element.name == b"rootfile"
        {
            package = element.get("full-path").map(str::to_owned);
            break;
        }
    }
    let package = package.ok_or(Nothing::Damaged)?;
    let listing = part(zip, &package)?.ok_or(Nothing::Damaged)?;
    let mut xml = Xml::new(&listing);
    let mut book = Book::default();
    while let Some(node) = xml.next() {
        let Node::Open(element) = node else { continue };
        match element.name.as_slice() {
            b"title" if book.meta.title.is_none() => book.meta.title = shown(&xml.text()),
            b"creator" if book.meta.author.is_none() => book.meta.author = shown(&xml.text()),
            b"meta" if element.get("name") == Some("cover") => {
                book.cover = element.get("content").map(str::to_owned);
            }
            b"item" if book.items.len() < ITEMS_MOST => {
                if let (Some(id), Some(href)) = (element.get("id"), element.get("href")) {
                    let properties = element.get("properties").unwrap_or_default();
                    book.items.push(Item {
                        id: id.to_owned(),
                        name: resolved(&package, href),
                        is_cover: properties.split_whitespace().any(|it| it == "cover-image"),
                    });
                }
            }
            b"itemref" if book.spine.len() < ITEMS_MOST => {
                book.spine.extend(element.get("idref").map(str::to_owned));
            }
            _ => {}
        }
    }
    Ok(book)
}

/// The name of the cover's picture.
pub fn cover(zip: &Zip) -> Option<String> {
    let book = book(zip).ok()?;
    let named = book.items.iter().find(|item| Some(&item.id) == book.cover.as_ref());
    let item = book.items.iter().find(|item| item.is_cover).or(named)?;
    Some(item.name.clone())
}

pub fn read(zip: &Zip, page: &mut Page) -> Result<Meta, Nothing> {
    let book = book(zip)?;
    let items: std::collections::HashMap<&str, &str> =
        book.items.iter().map(|item| (item.id.as_str(), item.name.as_str())).collect();
    for id in &book.spine {
        if page.is_full() {
            break;
        }
        let Some(name) = items.get(id.as_str()) else { continue };
        // A chapter that is broken is left out.
        if let Ok(Some(chapter)) = part(zip, name) {
            text(&chapter, page);
        }
    }
    Ok(book.meta)
}

/// The text of a chapter, which is XHTML. Its spaces are one where many, as
/// a browser shows them.
fn text(chapter: &[u8], page: &mut Page) {
    let mut xml = Xml::new(chapter);
    let (mut heading, mut bold, mut italic) = (0usize, 0usize, 0usize);
    // Whether a space is due before the next word.
    let mut space = false;
    while !page.is_full() {
        let Some(node) = xml.next() else { break };
        let (name, opened) = match node {
            Node::Open(element) => (element.name, true),
            Node::Close(name) => (name, false),
            Node::Text(words) => {
                let what = if heading > 0 {
                    Some(What::Heading)
                } else if bold > 0 {
                    Some(What::Strong)
                } else {
                    (italic > 0).then_some(What::Emphasis)
                };
                space |= words.starts_with(char::is_whitespace);
                for word in words.split_whitespace() {
                    if space && !page.text.is_empty() && !page.text.ends_with('\n') {
                        page.push(" ", None);
                    }
                    page.push(word, what);
                    space = true;
                }
                space = words.ends_with(char::is_whitespace);
                continue;
            }
        };
        let count = |it: &mut usize| {
            *it = if opened { *it + 1 } else { it.saturating_sub(1) };
        };
        match name.as_slice() {
            b"head" | b"script" | b"style" if opened => xml.skip(),
            b"h1" | b"h2" | b"h3" | b"h4" | b"h5" | b"h6" => {
                page.end_line();
                count(&mut heading);
            }
            b"b" | b"strong" => count(&mut bold),
            b"i" | b"em" => count(&mut italic),
            b"p" | b"div" | b"li" | b"br" | b"tr" => page.end_line(),
            _ => {}
        }
    }
    page.end_line();
}
