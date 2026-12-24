// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The XML of a document's parts, as a row of openings, texts and closings.
//! No DTD is read, so of the references only XML's five and those by number
//! say anything; others are dropped. Names are taken without their
//! prefixes.

use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

/// How deep elements may be in one another.
const DEPTH_MOST: usize = 256;

/// The next thing of a part.
#[derive(Debug)]
pub enum Node {
    Open(Element),
    Close(Vec<u8>),
    Text(String),
}

/// An element and its attributes.
#[derive(Debug)]
pub struct Element {
    pub name: Vec<u8>,
    attributes: Vec<(Vec<u8>, String)>,
}

impl Element {
    /// The attribute called `name`, whatever its prefix.
    pub fn get(&self, name: &str) -> Option<&str> {
        let is_it = |(its, _): &&(Vec<u8>, String)| local(its) == name.as_bytes();
        self.attributes.iter().find(is_it).map(|(_, value)| value.as_str())
    }

    /// The attribute called exactly `name`, prefix and all.
    pub fn get_full(&self, name: &str) -> Option<&str> {
        let is_it = |(its, _): &&(Vec<u8>, String)| its == name.as_bytes();
        self.attributes.iter().find(is_it).map(|(_, value)| value.as_str())
    }

    fn new(start: &BytesStart) -> Element {
        let attribute = |attribute: quick_xml::events::attributes::Attribute| {
            let raw = String::from_utf8_lossy(&attribute.value);
            let value = quick_xml::escape::unescape(&raw).map(std::borrow::Cow::into_owned);
            (attribute.key.as_ref().to_vec(), value.unwrap_or_else(|_| raw.into_owned()))
        };
        let mut attributes = start.attributes();
        let attributes = attributes.with_checks(false).map_while(Result::ok);
        // More than any of these formats has.
        let attributes = attributes.take(64).map(attribute).collect();
        Element { name: local(start.name().as_ref()).to_vec(), attributes }
    }
}

fn local(name: &[u8]) -> &[u8] {
    name.rsplit(|&byte| byte == b':').next().unwrap_or(name)
}

/// A part that is being read.
pub struct Xml<'a> {
    reader: Reader<&'a [u8]>,
    depth: usize,
}

impl<'a> Xml<'a> {
    pub fn new(part: &'a [u8]) -> Xml<'a> {
        let mut reader = Reader::from_reader(part);
        reader.config_mut().expand_empty_elements = true;
        Xml { reader, depth: 0 }
    }

    /// The next thing; none at the end, and where the part is broken or
    /// too deep, so that what stands before is still shown.
    pub fn next(&mut self) -> Option<Node> {
        loop {
            return Some(match self.reader.read_event().ok()? {
                Event::Start(start) => {
                    self.depth += 1;
                    if self.depth > DEPTH_MOST {
                        return None;
                    }
                    Node::Open(Element::new(&start))
                }
                Event::End(end) => {
                    self.depth = self.depth.saturating_sub(1);
                    Node::Close(local(end.name().as_ref()).to_vec())
                }
                Event::Text(text) => Node::Text(String::from_utf8_lossy(&text).into_owned()),
                Event::CData(text) => Node::Text(String::from_utf8_lossy(&text).into_owned()),
                Event::GeneralRef(name) => {
                    let letter = match name.resolve_char_ref() {
                        Ok(Some(letter)) => Some(letter),
                        _ => match &*name {
                            b"amp" => Some('&'),
                            b"lt" => Some('<'),
                            b"gt" => Some('>'),
                            b"quot" => Some('"'),
                            b"apos" => Some('\''),
                            _ => None,
                        },
                    };
                    let Some(letter) = letter else { continue };
                    Node::Text(letter.to_string())
                }
                Event::Eof => return None,
                _ => continue,
            });
        }
    }

    /// Passes over the rest of the element that was opened last.
    pub fn skip(&mut self) {
        let outside = self.depth.saturating_sub(1);
        while self.depth > outside && self.next().is_some() {}
    }

    /// The text within the element that was opened last, to its end.
    pub fn text(&mut self) -> String {
        let outside = self.depth.saturating_sub(1);
        let mut all = String::new();
        while self.depth > outside {
            match self.next() {
                // A word of a few letters or a cell, never a book.
                Some(Node::Text(text)) if all.len() < 1 << 16 => all.push_str(&text),
                Some(_) => {}
                None => break,
            }
        }
        all
    }
}
