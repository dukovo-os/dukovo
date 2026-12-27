// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! RTF, as far as its words go: groups in braces, control words after a
//! backslash, and text. Groups that hold no text of the document (tables of
//! colors, pictures, and all that are marked to be passed over) are passed
//! over.
//!
//! A byte of text is in the code page of its font (`\fcharset`), or else of
//! the file (`\ansicpg`), where a letter may take two. A letter given by its
//! number (`\u`) may take two numbers, its halves in UTF-16.

use std::collections::HashMap;

use encoding_rs::{Decoder, Encoding};
use file_work::inside::{Nothing, What};

use super::{Meta, Page, shown};

/// How deep groups may be in one another.
const DEPTH_MOST: usize = 256;

/// The most fonts whose code pages are kept, and the longest title or name.
const FONTS_MOST: usize = 4096;
const WORDS_MOST: usize = 4096;

/// What a group does with the text in it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Into {
    Page,
    /// The table of fonts, which says each one's code page.
    Fonts,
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
    font: Option<i64>,
    /// How many characters stand in for one given by its number.
    stand_ins: u32,
}

/// Windows' code page `number`, or one of the others that RTF names.
fn code_page(number: i64) -> Option<&'static Encoding> {
    Some(match number {
        866 => encoding_rs::IBM866,
        874 => encoding_rs::WINDOWS_874,
        932 => encoding_rs::SHIFT_JIS,
        936 => encoding_rs::GBK,
        949 => encoding_rs::EUC_KR,
        950 => encoding_rs::BIG5,
        1250 => encoding_rs::WINDOWS_1250,
        1251 => encoding_rs::WINDOWS_1251,
        1252 => encoding_rs::WINDOWS_1252,
        1253 => encoding_rs::WINDOWS_1253,
        1254 => encoding_rs::WINDOWS_1254,
        1255 => encoding_rs::WINDOWS_1255,
        1256 => encoding_rs::WINDOWS_1256,
        1257 => encoding_rs::WINDOWS_1257,
        1258 => encoding_rs::WINDOWS_1258,
        10_000 => encoding_rs::MACINTOSH,
        65_001 => encoding_rs::UTF_8,
        _ => return None,
    })
}

/// The code page of a font's character set; none where it is the file's.
fn character_set(number: i64) -> Option<&'static Encoding> {
    let page = match number {
        0 => 1252,
        77 => 10_000,
        128 => 932,
        129 => 949,
        134 => 936,
        136 => 950,
        161 => 1253,
        162 => 1254,
        163 => 1258,
        177 => 1255,
        178 => 1256,
        186 => 1257,
        204 => 1251,
        222 => 874,
        238 => 1250,
        _ => return None,
    };
    code_page(page)
}

/// The file as it is read.
struct Reader<'a> {
    page: &'a mut Page,
    group: Group,
    title: String,
    author: String,
    /// The code page of the file, and of the fonts that have their own.
    code_page: &'static Encoding,
    fonts: HashMap<i64, &'static Encoding>,
    /// The font that is being listed, and the one of text that names none.
    listed: i64,
    default_font: i64,
    /// The first byte of a letter of two, with the decoder that has it.
    half_byte: Option<Decoder>,
    /// The first half of a letter of two numbers.
    half_number: Option<u16>,
    /// How many characters are still to be passed over.
    skipped: u32,
}

impl Reader<'_> {
    fn put(&mut self, text: char) {
        // A half with a letter after it has lost its other one.
        self.half_number = None;
        let words = match self.group.into {
            Into::Page => {
                let what = if self.group.bold {
                    Some(What::Strong)
                } else {
                    self.group.italic.then_some(What::Emphasis)
                };
                self.page.push(text.encode_utf8(&mut [0; 4]), what);
                return;
            }
            Into::Title => &mut self.title,
            Into::Author => &mut self.author,
            Into::Fonts | Into::Info | Into::Nowhere => return,
        };
        if words.len() < WORDS_MOST {
            words.push(text);
        }
    }

    /// A byte of text.
    fn byte(&mut self, byte: u8) {
        if self.skipped > 0 {
            self.skipped -= 1;
            return;
        }
        // All code pages here have ASCII's letters as they are.
        if self.half_byte.is_none() && byte.is_ascii() {
            self.put(byte.into());
            return;
        }
        let mut decoder = self.half_byte.take().unwrap_or_else(|| {
            let font = self.group.font.unwrap_or(self.default_font);
            let encoding = self.fonts.get(&font).copied().unwrap_or(self.code_page);
            encoding.new_decoder_without_bom_handling()
        });
        // Room for what one byte can end: a letter or two.
        let mut letters = String::with_capacity(16);
        let _ = decoder.decode_to_string(&[byte], &mut letters, false);
        if letters.is_empty() {
            self.half_byte = Some(decoder);
        }
        letters.chars().for_each(|letter| self.put(letter));
    }

    /// The UTF-16 unit that `\u` gave.
    fn unit(&mut self, unit: u16) {
        match (self.half_number.take(), unit) {
            (_, 0xd800..0xdc00) => self.half_number = Some(unit),
            (Some(high), 0xdc00..0xe000) => {
                let letters = char::decode_utf16([high, unit]).filter_map(Result::ok);
                letters.for_each(|letter| self.put(letter));
            }
            _ => char::from_u32(unit.into()).into_iter().for_each(|letter| self.put(letter)),
        }
    }

    /// The control word `word` with its number.
    fn word(&mut self, word: &[u8], number: Option<i64>) {
        match word {
            b"par" | b"line" | b"sect" | b"page" | b"row" if self.group.into == Into::Page => {
                self.page.end_line();
            }
            b"b" => self.group.bold = number != Some(0),
            b"i" => self.group.italic = number != Some(0),
            b"plain" => {
                (self.group.bold, self.group.italic, self.group.font) = (false, false, None);
            }
            b"uc" => {
                let count = number.and_then(|it| u32::try_from(it).ok());
                self.group.stand_ins = count.unwrap_or(1);
            }
            b"u" => {
                // Numbers above 32767 are written as negative ones.
                let unit = number.map(|it| if it < 0 { it + 65_536 } else { it });
                if let Some(unit) = unit.and_then(|it| u16::try_from(it).ok()) {
                    self.unit(unit);
                }
                self.skipped = self.group.stand_ins.min(16);
            }
            b"ansicpg" => {
                self.code_page = number.and_then(code_page).unwrap_or(self.code_page);
            }
            b"mac" => self.code_page = encoding_rs::MACINTOSH,
            b"deff" => self.default_font = number.unwrap_or(0),
            b"f" => match number {
                Some(number) if self.group.into == Into::Fonts => self.listed = number,
                _ => self.group.font = number,
            },
            b"fcharset" | b"cpg" if self.group.into == Into::Fonts => {
                let of = if word == b"cpg" { code_page } else { character_set };
                if let Some(encoding) = number.and_then(of)
                    && self.fonts.len() < FONTS_MOST
                {
                    self.fonts.insert(self.listed, encoding);
                }
            }
            b"tab" | b"cell" => self.put('\t'),
            b"emdash" => self.put('—'),
            b"endash" => self.put('–'),
            b"lquote" => self.put('‘'),
            b"rquote" => self.put('’'),
            b"ldblquote" => self.put('“'),
            b"rdblquote" => self.put('”'),
            b"bullet" => self.put('•'),
            _ => self.destination(word),
        }
    }

    /// A control word that says what the rest of its group is.
    fn destination(&mut self, word: &[u8]) {
        let into = &mut self.group.into;
        match word {
            b"fonttbl" => *into = Into::Fonts,
            b"info" => *into = Into::Info,
            // One said again takes the place of the first.
            b"title" if *into == Into::Info => {
                self.title.clear();
                *into = Into::Title;
            }
            b"author" if *into == Into::Info => {
                self.author.clear();
                *into = Into::Author;
            }
            b"colortbl" | b"stylesheet" | b"pict" | b"object" | b"header" | b"footer"
            | b"footnote" | b"fldinst" | b"listtable" | b"operator" | b"company" | b"subject"
            | b"keywords" => *into = Into::Nowhere,
            _ => {}
        }
    }

    /// What stands after a backslash at the start of `rest`; gives what
    /// follows it.
    fn control<'b>(&mut self, rest: &'b [u8]) -> &'b [u8] {
        let letters = rest.iter().take_while(|byte| byte.is_ascii_alphabetic()).count();
        if letters == 0 {
            let Some((&symbol, mut rest)) = rest.split_first() else { return rest };
            match symbol {
                b'\'' => {
                    let code = rest.get(..2).and_then(|two| str::from_utf8(two).ok());
                    let code = code.and_then(|two| u8::from_str_radix(two, 16).ok());
                    rest = rest.get(2..).unwrap_or_default();
                    code.into_iter().for_each(|code| self.byte(code));
                }
                // A table of fonts that is passed over still says what its
                // fonts are.
                b'*' if self.group.into != Into::Fonts => self.group.into = Into::Nowhere,
                b'~' => self.put('\u{a0}'),
                b'\\' | b'{' | b'}' => self.put(symbol.into()),
                _ => {}
            }
            return rest;
        }
        let (word, after) = rest.split_at(letters);
        let sign = usize::from(after.first() == Some(&b'-'));
        let digits = after.iter().skip(sign).take_while(|byte| byte.is_ascii_digit());
        let length = sign + digits.count();
        let (number, after) = after.split_at(length.min(after.len()));
        let number = str::from_utf8(number).ok().and_then(|it| it.parse::<i64>().ok());
        // One space ends a control word and is part of it.
        let after = after.strip_prefix(b" ").unwrap_or(after);
        self.half_byte = None;
        // Bytes that are not text follow.
        if word == b"bin" {
            let length = number.and_then(|it| usize::try_from(it).ok());
            return length.and_then(|length| after.get(length..)).unwrap_or_default();
        }
        self.word(word, number);
        after
    }
}

pub fn read(mut rest: &[u8], page: &mut Page) -> Result<Meta, Nothing> {
    let mut groups = Vec::new();
    let group = Group { into: Into::Page, bold: false, italic: false, font: None, stand_ins: 1 };
    let mut reader = Reader {
        page,
        group,
        title: String::new(),
        author: String::new(),
        code_page: encoding_rs::WINDOWS_1252,
        fonts: HashMap::new(),
        listed: 0,
        default_font: 0,
        half_byte: None,
        half_number: None,
        skipped: 0,
    };
    // Each turn takes a byte at the least.
    while let Some((&byte, after)) = rest.split_first() {
        if reader.page.is_full() {
            break;
        }
        rest = after;
        match byte {
            b'{' => {
                if groups.len() >= DEPTH_MOST {
                    return Err(Nothing::TooLarge);
                }
                groups.push(reader.group);
                reader.half_byte = None;
            }
            b'}' => {
                reader.group = groups.pop().ok_or(Nothing::Damaged)?;
                reader.half_byte = None;
            }
            b'\\' => rest = reader.control(rest),
            b'\r' | b'\n' => {}
            byte => reader.byte(byte),
        }
    }
    reader.page.end_line();
    Ok(Meta { title: shown(&reader.title), author: shown(&reader.author), pages: None })
}
