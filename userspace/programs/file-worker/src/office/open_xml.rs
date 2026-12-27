// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Office Open XML: documents (`w:`), workbooks and presentations (`a:`).
//! `[Content_Types].xml` says which of the three a package is, and each
//! part names its neighbors in a `.rels` file beside it.

use std::collections::HashMap;

use file_work::inside::{Nothing, What};

use super::numbers::Styles;
use super::xml::{Node, Xml};
use super::{Format, Meta, Page, part, shown};
use crate::archives::zip::Zip;

/// The part that says what the others are.
pub const TYPES: &str = "[Content_Types].xml";

/// The most sheets or slides that are read, and shared texts of a workbook.
const PARTS_MOST: usize = 1000;
const SHARED_MOST: usize = 1 << 20;
/// The last column a sheet may have.
const COLUMNS_MOST: usize = 16_384;

/// The format of a package by its types; none for other packages.
pub fn format(types: &[u8]) -> Option<Format> {
    let mut xml = Xml::new(types);
    while let Some(node) = xml.next() {
        let Node::Open(element) = node else { continue };
        let Some(kind) = element.get("ContentType").filter(|kind| kind.ends_with(".main+xml"))
        else {
            continue;
        };
        let name = element.get("PartName")?.trim_start_matches('/').to_owned();
        return if kind.contains("wordprocessingml") || kind.contains("ms-word.") {
            Some(Format::Word(name))
        } else if kind.contains("spreadsheetml") || kind.contains("ms-excel.") {
            Some(Format::Sheet(name))
        } else if kind.contains("presentationml") || kind.contains("ms-powerpoint.") {
            Some(Format::Slides(name))
        } else {
            None
        };
    }
    None
}

pub fn read(zip: &Zip, format: &Format, page: &mut Page) -> Result<Meta, Nothing> {
    let meta = meta(zip);
    match format {
        Format::Word(main) => {
            let part = part(zip, main)?.ok_or(Nothing::Damaged)?;
            flow(&part, page);
        }
        Format::Slides(main) => {
            for (_, slide) in listed(zip, main, b"sldId")? {
                if page.is_full() {
                    break;
                }
                if let Some(slide) = part(zip, &slide)? {
                    flow(&slide, page);
                }
            }
        }
        Format::Sheet(main) => workbook(zip, main, page)?,
        Format::OpenDocument | Format::OpenSheet | Format::Epub => return Err(Nothing::Unknown),
    }
    Ok(meta)
}

fn meta(zip: &Zip) -> Meta {
    let mut meta = Meta::default();
    for name in ["docProps/core.xml", "docProps/app.xml"] {
        let Ok(Some(part)) = part(zip, name) else { continue };
        let mut xml = Xml::new(&part);
        while let Some(node) = xml.next() {
            let Node::Open(element) = node else { continue };
            match element.name.as_slice() {
                b"title" => meta.title = shown(&xml.text()),
                b"creator" => meta.author = shown(&xml.text()),
                b"Pages" | b"Slides" => {
                    meta.pages = xml.text().trim().parse().ok().filter(|&pages| pages > 0);
                }
                // The titles of its own parts.
                b"TitlesOfParts" => xml.skip(),
                _ => {}
            }
        }
    }
    meta
}

/// The text of a part with paragraphs (`p`) of runs (`r`) of text (`t`), as
/// documents and slides have it.
fn flow(part: &[u8], page: &mut Page) {
    let mut xml = Xml::new(part);
    // A paragraph is a heading by its style, a slide's title by its shape.
    let (mut heading, mut title) = (false, false);
    let (mut bold, mut italic, mut is_text) = (false, false, false);
    while !page.is_full() {
        let Some(node) = xml.next() else { break };
        match node {
            Node::Open(element) => {
                let is_on = |value: Option<&str>| !matches!(value, Some("0" | "false" | "none"));
                match element.name.as_slice() {
                    b"t" => is_text = true,
                    b"r" => (bold, italic) = (false, false),
                    b"b" => bold = is_on(element.get("val")),
                    b"i" => italic = is_on(element.get("val")),
                    b"rPr" => {
                        bold = element.get("b").is_some_and(|value| is_on(Some(value)));
                        italic = element.get("i").is_some_and(|value| is_on(Some(value)));
                    }
                    b"pStyle" => {
                        let style = element.get("val").unwrap_or_default();
                        heading = style.starts_with("Heading") || style == "Title";
                    }
                    // A slide's placeholder for its title.
                    b"ph" => {
                        title = matches!(element.get("type"), Some("title" | "ctrTitle"));
                    }
                    b"tab" if element.get("pos").is_none() => page.tab(),
                    b"br" => page.end_line(),
                    // The same again, for programs of old.
                    b"Fallback" => xml.skip(),
                    _ => {}
                }
            }
            Node::Close(name) => match name.as_slice() {
                b"t" => is_text = false,
                b"p" => {
                    page.end_line();
                    heading = false;
                    // A paragraph's own run properties end with it.
                    (bold, italic) = (false, false);
                }
                b"pPr" => (bold, italic) = (false, false),
                b"sp" => title = false,
                b"body" => break,
                _ => {}
            },
            Node::Text(text) if is_text => {
                let what = if heading || title {
                    Some(What::Heading)
                } else if bold {
                    Some(What::Strong)
                } else {
                    italic.then_some(What::Emphasis)
                };
                page.push(&text, what);
            }
            Node::Text(_) => {}
        }
    }
}

/// The name of the part that `target` in the relations of `of` means.
fn joined(of: &str, target: &str) -> String {
    if let Some(whole) = target.strip_prefix('/') {
        return whole.to_owned();
    }
    let mut names: Vec<&str> = of.split('/').collect();
    names.pop();
    for name in target.split('/') {
        match name {
            ".." => {
                names.pop();
            }
            "." => {}
            name => names.push(name),
        }
    }
    names.join("/")
}

/// The parts that the elements called `element` in `main` name, in their
/// order, each with its `name` attribute.
fn listed(zip: &Zip, main: &str, element: &[u8]) -> Result<Vec<(String, String)>, Nothing> {
    let (folder, file) = main.rsplit_once('/').unwrap_or(("", main));
    let relations = format!("{folder}/_rels/{file}.rels");
    let relations = part(zip, relations.trim_start_matches('/'))?.ok_or(Nothing::Damaged)?;
    let mut targets = HashMap::new();
    let mut xml = Xml::new(&relations);
    while let Some(node) = xml.next() {
        if let Node::Open(relation) = node
            && let (Some(id), Some(target)) = (relation.get("Id"), relation.get("Target"))
        {
            targets.insert(id.to_owned(), joined(main, target));
        }
    }
    let part = part(zip, main)?.ok_or(Nothing::Damaged)?;
    let mut xml = Xml::new(&part);
    let mut listed = Vec::new();
    while let Some(node) = xml.next() {
        let Node::Open(it) = node else { continue };
        if it.name != element || listed.len() >= PARTS_MOST {
            continue;
        }
        if let Some(target) = it.get_full("r:id").and_then(|id| targets.get(id)) {
            listed.push((it.get("name").unwrap_or_default().to_owned(), target.clone()));
        }
    }
    Ok(listed)
}

/// The texts that cells name by their number.
fn shared(zip: &Zip) -> Result<Vec<String>, Nothing> {
    let Some(part) = part(zip, "xl/sharedStrings.xml")? else { return Ok(Vec::new()) };
    let mut xml = Xml::new(&part);
    let mut texts: Vec<String> = Vec::new();
    while let Some(node) = xml.next() {
        let Node::Open(element) = node else { continue };
        match element.name.as_slice() {
            b"si" if texts.len() < SHARED_MOST => texts.push(String::new()),
            b"t" => {
                let text = xml.text();
                if let Some(last) = texts.last_mut() {
                    last.push_str(&text);
                }
            }
            // How to say it in Japanese.
            b"rPh" => xml.skip(),
            _ => {}
        }
    }
    Ok(texts)
}

/// The column of a cell's name, "C7" being in the third, from 0.
fn column(name: &str) -> Option<usize> {
    let letters = name.bytes().take_while(u8::is_ascii_uppercase).take(3);
    let number = letters.fold(0, |number, letter| number * 26 + usize::from(letter - b'A' + 1));
    number.checked_sub(1).filter(|&column| column < COLUMNS_MOST)
}

/// How the workbook's numbers are shown; without its styles, as they are.
fn styles(zip: &Zip, main: &str) -> Styles {
    let styles = part(zip, "xl/styles.xml").ok().flatten();
    let mut styles = styles.map_or_else(Styles::default, |part| Styles::read(&part));
    if let Ok(Some(workbook)) = part(zip, main) {
        let mut xml = Xml::new(&workbook);
        while let Some(node) = xml.next() {
            if let Node::Open(element) = node
                && element.name == b"workbookPr"
            {
                styles.from_1904 = matches!(element.get("date1904"), Some("1" | "true"));
                break;
            }
        }
    }
    styles
}

fn workbook(zip: &Zip, main: &str, page: &mut Page) -> Result<(), Nothing> {
    let shared = shared(zip)?;
    let styles = styles(zip, main);
    for (name, sheet) in listed(zip, main, b"sheet")? {
        if page.is_full() {
            break;
        }
        let Some(sheet) = part(zip, &sheet)? else { continue };
        page.push(&name, Some(What::Heading));
        page.end_line();
        let mut xml = Xml::new(&sheet);
        // The kind and style of the cell, and the column the line has
        // reached.
        let mut kind = String::new();
        let mut style = None;
        let (mut at, mut next) = (0, 0);
        while !page.is_full() {
            let Some(node) = xml.next() else { break };
            match node {
                Node::Open(element) => match element.name.as_slice() {
                    b"row" => (at, next) = (0, 0),
                    b"c" => {
                        element.get("t").unwrap_or_default().clone_into(&mut kind);
                        style = element.get("s").map(str::to_owned);
                        next = element.get("r").and_then(column).unwrap_or(next).max(next);
                    }
                    b"v" | b"t" => {
                        let value = xml.text();
                        let number;
                        let value = match kind.as_str() {
                            "s" => {
                                let at = value.trim().parse::<usize>().ok();
                                at.and_then(|at| shared.get(at)).map_or("", String::as_str)
                            }
                            "b" if value.trim() == "1" => "TRUE",
                            "b" => "FALSE",
                            "" | "n" => {
                                number = styles.show(&value, style.as_deref());
                                number.as_deref().unwrap_or(&value)
                            }
                            _ => &value,
                        };
                        while at < next && !page.is_full() {
                            page.tab();
                            at += 1;
                        }
                        page.push(value, None);
                    }
                    // A formula, of which the value is shown.
                    b"f" => xml.skip(),
                    _ => {}
                },
                Node::Close(element) => match element.as_slice() {
                    b"c" => next += 1,
                    b"row" => page.end_line(),
                    _ => {}
                },
                Node::Text(_) => {}
            }
        }
        page.end_line();
    }
    Ok(())
}
