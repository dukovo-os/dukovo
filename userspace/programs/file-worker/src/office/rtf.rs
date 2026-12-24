// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! RTF, as far as its words go: groups in braces, control words after a
//! backslash, and text. Groups that hold no text of the document (tables of
//! fonts and colors, pictures, and all that are marked to be passed over)
//! are passed over.

use file_work::inside::{Nothing, What};

use super::{Meta, Page, shown};

/// How deep groups may be in one another.
const DEPTH_MOST: usize = 256;

/// What a group does with the text in it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Into {
    Page,
    /// The group `info`, whose own groups name what they hold.
    Info,
    Title,
    Author,
    Nowhere,
}

/// What holds within a group and ends with it.
#[derive(Clone, Copy)]
struct Group {
    into: Into,
    bold: bool,
    italic: bool,
    /// How many characters stand in for one given by its number.
    stand_ins: u32,
}

/// Windows' code page 1252 from 0x80 to 0x9f; the rest is Latin-1.
const WINDOWS: &str = "€\u{81}‚ƒ„…†‡ˆ‰Š‹Œ\u{8d}Ž\u{8f}\u{90}‘’“”•–—˜™š›œ\u{9d}žŸ";

fn letter(byte: u8) -> char {
    let windows = byte.checked_sub(0x80).and_then(|at| WINDOWS.chars().nth(at.into()));
    windows.unwrap_or(char::from(byte))
}

#[derive(Default)]
struct Words {
    title: String,
    author: String,
}

pub fn read(mut rest: &[u8], page: &mut Page) -> Result<Meta, Nothing> {
    let mut groups = Vec::new();
    let mut group = Group { into: Into::Page, bold: false, italic: false, stand_ins: 1 };
    let mut words = Words::default();
    let mut skipped = 0;
    let put = |text: char, group: Group, page: &mut Page, words: &mut Words| match group.into {
        Into::Page => {
            let what = if group.bold {
                Some(What::Strong)
            } else {
                group.italic.then_some(What::Emphasis)
            };
            page.push(text.encode_utf8(&mut [0; 4]), what);
        }
        Into::Title if words.title.len() < 4096 => words.title.push(text),
        Into::Author if words.author.len() < 4096 => words.author.push(text),
        _ => {}
    };
    // Each turn takes a byte at the least.
    while let Some((&byte, after)) = rest.split_first() {
        if page.is_full() {
            break;
        }
        rest = after;
        match byte {
            b'{' => {
                if groups.len() >= DEPTH_MOST {
                    return Err(Nothing::TooLarge);
                }
                groups.push(group);
            }
            b'}' => group = groups.pop().ok_or(Nothing::Damaged)?,
            b'\\' => {
                let letters = rest.iter().take_while(|byte| byte.is_ascii_alphabetic()).count();
                if letters == 0 {
                    let Some((&symbol, after)) = rest.split_first() else { break };
                    rest = after;
                    match symbol {
                        b'\'' => {
                            let code = rest.get(..2).and_then(|two| str::from_utf8(two).ok());
                            let code = code.and_then(|two| u8::from_str_radix(two, 16).ok());
                            rest = rest.get(2..).unwrap_or_default();
                            if skipped > 0 {
                                skipped -= 1;
                            } else if let Some(code) = code {
                                put(letter(code), group, page, &mut words);
                            }
                        }
                        b'*' => group.into = Into::Nowhere,
                        b'~' => put('\u{a0}', group, page, &mut words),
                        b'\\' | b'{' | b'}' => put(symbol.into(), group, page, &mut words),
                        _ => {}
                    }
                    continue;
                }
                let (word, after) = rest.split_at(letters);
                let sign = usize::from(after.first() == Some(&b'-'));
                let digits = after.iter().skip(sign).take_while(|byte| byte.is_ascii_digit());
                let length = sign + digits.count();
                let (number, after) = after.split_at(length.min(after.len()));
                let number = str::from_utf8(number).ok().and_then(|it| it.parse::<i64>().ok());
                // One space ends a control word and is part of it.
                rest = after.strip_prefix(b" ").unwrap_or(after);
                match word {
                    b"par" | b"line" | b"sect" | b"page" | b"row" if group.into == Into::Page => {
                        page.end_line();
                    }
                    b"tab" | b"cell" => put('\t', group, page, &mut words),
                    b"b" => group.bold = number != Some(0),
                    b"i" => group.italic = number != Some(0),
                    b"plain" => (group.bold, group.italic) = (false, false),
                    b"uc" => {
                        group.stand_ins = number.and_then(|it| u32::try_from(it).ok()).unwrap_or(1);
                    }
                    b"u" => {
                        // Numbers above 32767 are written as negative ones.
                        let code = number.map(|it| if it < 0 { it + 65_536 } else { it });
                        let code = code.and_then(|it| u32::try_from(it).ok());
                        if let Some(text) = code.and_then(char::from_u32) {
                            put(text, group, page, &mut words);
                        }
                        skipped = group.stand_ins.min(16);
                    }
                    // Bytes that are not text follow.
                    b"bin" => {
                        let length = number.and_then(|it| usize::try_from(it).ok());
                        rest = length.and_then(|length| rest.get(length..)).unwrap_or_default();
                    }
                    b"emdash" => put('—', group, page, &mut words),
                    b"endash" => put('–', group, page, &mut words),
                    b"lquote" => put('‘', group, page, &mut words),
                    b"rquote" => put('’', group, page, &mut words),
                    b"ldblquote" => put('“', group, page, &mut words),
                    b"rdblquote" => put('”', group, page, &mut words),
                    b"bullet" => put('•', group, page, &mut words),
                    b"info" => group.into = Into::Info,
                    // One said again takes the place of the first.
                    b"title" if group.into == Into::Info => {
                        words.title.clear();
                        group.into = Into::Title;
                    }
                    b"author" if group.into == Into::Info => {
                        words.author.clear();
                        group.into = Into::Author;
                    }
                    b"fonttbl" | b"colortbl" | b"stylesheet" | b"pict" | b"object" | b"header"
                    | b"footer" | b"footnote" | b"fldinst" | b"listtable" | b"operator"
                    | b"company" | b"subject" | b"keywords" => group.into = Into::Nowhere,
                    _ => {}
                }
            }
            b'\r' | b'\n' => {}
            _ if skipped > 0 => skipped -= 1,
            byte => put(letter(byte), group, page, &mut words),
        }
    }
    page.end_line();
    Ok(Meta { title: shown(&words.title), author: shown(&words.author), pages: None })
}
