// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The words of HTML and XML, without tags, scripts and styles.

use file_work::inside::WORD_MAX;
use quick_xml::escape::unescape;

use super::colors::tags::{end_of, letter, tag_name};
use crate::page::Page;

/// Elements whose words stand within a line; those of all others are lines
/// of their own.
const WITHIN_A_LINE: &str = " a abbr b bdi bdo cite code data del dfn em font i ins kbd label mark q s samp small span \
     strong sub sup time tt u var ";

/// Elements whose words are none of the text's.
const UNREAD: &str = " script style template svg math noscript ";

fn is_among(name: &str, names: &str) -> bool {
    !name.is_empty() && names.split(' ').any(|its| its.eq_ignore_ascii_case(name))
}

/// Writes the words of `text` into `page`, and gives its title.
pub fn write(text: &str, page: &mut Page) {
    let _ = titled(text, page);
}

/// Writes the words of `text` into `page`, and gives its title: what its
/// element `title` says.
pub fn titled(text: &str, page: &mut Page) -> Option<String> {
    let mut title = None;
    let mut rest = text;
    while !rest.is_empty() && !page.is_full() {
        let past = |end: &str| rest.find(end).map_or(rest.len(), |at| at + end.len());
        let length = if rest.starts_with("<!--") {
            past("-->")
        } else if let Some(inner) = rest.strip_prefix("<![CDATA[") {
            words(&inner[..inner.find("]]>").unwrap_or(inner.len())], page);
            past("]]>")
        } else if let Some(its) = rest.strip_prefix('<') {
            let its = its.strip_prefix('/').unwrap_or(its);
            let name = &its[..tag_name(its)];
            if !is_among(name, WITHIN_A_LINE) {
                page.end_line();
            }
            let end = past(">");
            let is_start = !rest.starts_with("</") && !rest[..end].ends_with("/>");
            if is_start && is_among(name, UNREAD) {
                end + end_of(name, &rest[end..])
            } else if is_start && title.is_none() && name.eq_ignore_ascii_case("title") {
                let length = end_of(name, &rest[end..]);
                title = named(&rest[end..end + length]);
                end + length
            } else {
                end
            }
        } else {
            let length = rest.find('<').unwrap_or(rest.len());
            words(&rest[..length], page);
            length
        };
        rest = &rest[length..];
    }
    title
}

/// What a title says, if it can be shown.
fn named(title: &str) -> Option<String> {
    let mut page = Page::new(1, WORD_MAX);
    words(title, &mut page);
    let (title, _) = page.words();
    let title = title.trim();
    (!title.is_empty()).then(|| title.to_owned())
}

/// Writes words between tags, whose room is all alike.
fn words(text: &str, page: &mut Page) {
    let mut rest = text;
    while let Some(next) = rest.chars().next() {
        let length = if next.is_whitespace() {
            page.room();
            rest.len() - rest.trim_start().len()
        } else if next == '&' && letter(rest) > 0 {
            let length = letter(rest);
            page.push(&unescape(&rest[..length]).unwrap_or_default(), None);
            length
        } else {
            let end = |it: char| it.is_whitespace() || it == '&';
            let length =
                rest[next.len_utf8()..].find(end).map_or(rest.len(), |at| at + next.len_utf8());
            page.push(&rest[..length], None);
            length
        };
        rest = &rest[length..];
    }
}
