// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The messages of an app and its parser, and their bytes: a number for
//! what is said, and then its fields in order.

use std::ops::Range;

use crate::fields::{Fields, Malformed, put_offset, put_range};
use crate::{Answer, FOLDS_MAX, Language, Question, SHOWN_MAX, SPANS_MAX, Span, TEXT_MAX, Token};

/// The bytes of a [`Replace`] without its text, of a [`Span`] and of a fold.
const REPLACE_BYTES: usize = 12;
const SPAN_BYTES: usize = 9;
const FOLD_BYTES: usize = 8;

/// A part of a text, and what takes its place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Replace<'a> {
    /// The bytes that go, by the text as it was before the edit.
    pub range: Range<usize>,
    /// What comes there.
    pub text: &'a str,
}

/// What an app tells its parser. `document` is a number that the app gives
/// a text, and `revision` one that it gives each state of one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToParser<'a> {
    /// A text, `length` bytes in the file beside this. It takes the place of
    /// one with the same number.
    Open {
        /// The number of the text.
        document: u32,
        /// The state it is in.
        revision: u64,
        /// The language it is in.
        language: Language,
        /// How many bytes it has.
        length: usize,
    },
    /// The text changed. The parts are in order and apart.
    Edit {
        /// The number of the text.
        document: u32,
        /// The state it is in now.
        revision: u64,
        /// What changed.
        parts: Vec<Replace<'a>>,
    },
    /// This part shows. It is colored now, and again after each edit, until
    /// another part shows.
    Show {
        /// The number of the text.
        document: u32,
        /// Its bytes, by the last state that was told, as far as there are
        /// any.
        range: Range<usize>,
    },
    /// What can be folded is asked for, once.
    Folds {
        /// The number of the text.
        document: u32,
    },
    /// What is around a part is asked for, once.
    Around {
        /// The number of the text.
        document: u32,
        /// The part, by the last state that was told.
        range: Range<usize>,
    },
    /// Something is asked of the whole text, once. The answer is about the
    /// state that was told last.
    Ask {
        /// The number of the text.
        document: u32,
        /// What is asked.
        question: Question,
    },
    /// The text is needed no more.
    Close {
        /// The number of the text.
        document: u32,
    },
}

impl<'a> ToParser<'a> {
    /// The message with these bytes.
    ///
    /// # Errors
    ///
    /// [`Malformed`] for bytes that are none.
    pub fn read(bytes: &'a [u8]) -> Result<ToParser<'a>, Malformed> {
        let mut fields = Fields(bytes);
        let (kind, document) = (fields.byte()?, fields.word()?);
        let message = match kind {
            1 => {
                let revision = fields.long()?;
                let language = Language::from_number(fields.byte()?).ok_or(Malformed)?;
                let length = fields.word()? as usize;
                if length > TEXT_MAX {
                    return Err(Malformed);
                }
                ToParser::Open { document, revision, language, length }
            }
            2 => {
                let revision = fields.long()?;
                let count = fields.count(REPLACE_BYTES, usize::MAX)?;
                let mut heads = Fields(fields.bytes(count * REPLACE_BYTES)?);
                let mut parts = Vec::with_capacity(count);
                let mut end = 0;
                for _ in 0..count {
                    let range = heads.range()?;
                    let text = fields.bytes(heads.word()? as usize)?;
                    if range.start < end {
                        return Err(Malformed);
                    }
                    end = range.end;
                    let text = std::str::from_utf8(text).map_err(|_| Malformed)?;
                    parts.push(Replace { range, text });
                }
                ToParser::Edit { document, revision, parts }
            }
            3 => ToParser::Show { document, range: fields.range()? },
            4 => ToParser::Folds { document },
            5 => ToParser::Around { document, range: fields.range()? },
            6 => ToParser::Close { document },
            7 => ToParser::Ask { document, question: Question::read(&mut fields)? },
            _ => return Err(Malformed),
        };
        fields.end()?;
        Ok(message)
    }

    /// Writes its bytes at the end of `out`.
    pub fn write(&self, out: &mut Vec<u8>) {
        match self {
            ToParser::Open { document, revision, language, length } => {
                start(out, 1, *document);
                out.extend(revision.to_le_bytes());
                out.push(*language as u8);
                put_offset(out, *length);
            }
            ToParser::Edit { document, revision, parts } => {
                start(out, 2, *document);
                out.extend(revision.to_le_bytes());
                put_offset(out, parts.len());
                for part in parts {
                    put_range(out, &part.range);
                    put_offset(out, part.text.len());
                }
                for part in parts {
                    out.extend(part.text.as_bytes());
                }
            }
            ToParser::Show { document, range } => {
                start(out, 3, *document);
                put_range(out, range);
            }
            ToParser::Folds { document } => start(out, 4, *document),
            ToParser::Around { document, range } => {
                start(out, 5, *document);
                put_range(out, range);
            }
            ToParser::Close { document } => start(out, 6, *document),
            ToParser::Ask { document, question } => {
                start(out, 7, *document);
                out.push(*question as u8);
            }
        }
    }

    /// How many descriptors are beside it.
    #[must_use]
    pub fn beside(&self) -> usize {
        usize::from(matches!(self, ToParser::Open { .. }))
    }
}

/// What is around a part of a text.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Around {
    /// The smallest thing of the language's that has the part in it and is
    /// larger: a value, the pair it is in, the object that has the pair.
    /// None around the whole text.
    pub node: Option<Range<usize>>,
    /// The bracket or quote that the part is at, and the one that belongs to
    /// it, in the order of the text.
    pub brackets: Option<(Range<usize>, Range<usize>)>,
}

/// Why a text has no colors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum NoColors {
    /// It is larger than a parser takes, or takes more memory.
    TooLarge,
    /// Reading it took too long.
    TooSlow,
    /// An edit was of another text than the parser has. The app sends the
    /// text again.
    OutOfStep,
}

impl NoColors {
    const ALL: [NoColors; 3] = [NoColors::TooLarge, NoColors::TooSlow, NoColors::OutOfStep];
}

/// What a parser tells the app. All offsets are by the text in the state
/// `revision`, which may be one that the app has left.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FromParser {
    /// What a part of the text is made of.
    Colored {
        /// The number of the text.
        document: u32,
        /// The state it was read in.
        revision: u64,
        /// The part: what shows, or as much of it as had
        /// [`SPANS_MAX`] spans.
        range: Range<usize>,
        /// What it is made of, in order and apart. The rest is plain.
        spans: Vec<Span>,
    },
    /// What can be folded, in the order of where it starts.
    Folds {
        /// The number of the text.
        document: u32,
        /// The state it was read in.
        revision: u64,
        /// Each from its first byte to its last, over more than one line.
        folds: Vec<Range<usize>>,
    },
    /// What is around a part.
    Around {
        /// The number of the text.
        document: u32,
        /// The state it was read in.
        revision: u64,
        /// The part that was asked about.
        range: Range<usize>,
        /// What is around it.
        around: Around,
    },
    /// What was asked of the whole text.
    Answered {
        /// The number of the text.
        document: u32,
        /// The state it was read in.
        revision: u64,
        /// The answer.
        answer: Answer,
    },
    /// The text gets no colors any more.
    Refused {
        /// The number of the text.
        document: u32,
        /// Why.
        why: NoColors,
    },
    /// The parser still reads.
    Working,
}

impl FromParser {
    /// The message with these bytes. What it says of a text is not held
    /// against the text here, but its parts are in order, not empty and
    /// apart.
    ///
    /// # Errors
    ///
    /// [`Malformed`] for bytes that are none.
    pub fn read(bytes: &[u8]) -> Result<FromParser, Malformed> {
        let mut fields = Fields(bytes);
        let (kind, document) = (fields.byte()?, fields.word()?);
        let message = match kind {
            1 => {
                let (revision, range) = (fields.long()?, fields.range()?);
                let count = fields.count(SPAN_BYTES, SPANS_MAX)?;
                if range.len() > SHOWN_MAX {
                    return Err(Malformed);
                }
                let mut spans = Vec::with_capacity(count);
                let mut end = range.start;
                for _ in 0..count {
                    let part = fields.range()?;
                    let token = Token::from_number(fields.byte()?).ok_or(Malformed)?;
                    if part.start < end || part.is_empty() || part.end > range.end {
                        return Err(Malformed);
                    }
                    end = part.end;
                    spans.push(Span { range: part, token });
                }
                FromParser::Colored { document, revision, range, spans }
            }
            2 => {
                let revision = fields.long()?;
                let count = fields.count(FOLD_BYTES, FOLDS_MAX)?;
                let mut folds: Vec<Range<usize>> = Vec::with_capacity(count);
                for _ in 0..count {
                    let fold = fields.range()?;
                    let in_order = folds.last().is_none_or(|last| last.start <= fold.start);
                    if !in_order || fold.is_empty() {
                        return Err(Malformed);
                    }
                    folds.push(fold);
                }
                FromParser::Folds { document, revision, folds }
            }
            3 => {
                let (revision, range) = (fields.long()?, fields.range()?);
                let has = fields.byte()?;
                let node = (has & 1 != 0).then(|| fields.range()).transpose()?;
                let brackets = match has & 2 {
                    0 => None,
                    _ => Some((fields.range()?, fields.range()?)),
                };
                let is_apart =
                    brackets.as_ref().is_none_or(|(open, close)| open.end <= close.start);
                if has > 3 || !is_apart {
                    return Err(Malformed);
                }
                let around = Around { node, brackets };
                FromParser::Around { document, revision, range, around }
            }
            4 => {
                let why = NoColors::ALL.get(usize::from(fields.byte()?)).ok_or(Malformed)?;
                FromParser::Refused { document, why: *why }
            }
            5 => FromParser::Working,
            6 => {
                let revision = fields.long()?;
                FromParser::Answered { document, revision, answer: Answer::read(&mut fields)? }
            }
            _ => return Err(Malformed),
        };
        fields.end()?;
        Ok(message)
    }

    /// Writes its bytes at the end of `out`.
    pub fn write(&self, out: &mut Vec<u8>) {
        match self {
            FromParser::Colored { document, revision, range, spans } => {
                start(out, 1, *document);
                out.extend(revision.to_le_bytes());
                put_range(out, range);
                put_offset(out, spans.len());
                for span in spans {
                    put_range(out, &span.range);
                    out.push(span.token as u8);
                }
            }
            FromParser::Folds { document, revision, folds } => {
                start(out, 2, *document);
                out.extend(revision.to_le_bytes());
                put_offset(out, folds.len());
                for fold in folds {
                    put_range(out, fold);
                }
            }
            FromParser::Around { document, revision, range, around } => {
                start(out, 3, *document);
                out.extend(revision.to_le_bytes());
                put_range(out, range);
                let Around { node, brackets } = around;
                out.push(u8::from(node.is_some()) | u8::from(brackets.is_some()) << 1);
                if let Some(node) = node {
                    put_range(out, node);
                }
                if let Some((open, close)) = brackets {
                    put_range(out, open);
                    put_range(out, close);
                }
            }
            FromParser::Refused { document, why } => {
                start(out, 4, *document);
                out.push(*why as u8);
            }
            FromParser::Working => start(out, 5, 0),
            FromParser::Answered { document, revision, answer } => {
                start(out, 6, *document);
                out.extend(revision.to_le_bytes());
                answer.write(out);
            }
        }
    }
}

fn start(out: &mut Vec<u8>, kind: u8, document: u32) {
    out.push(kind);
    out.extend(document.to_le_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Defined, Item, List, Names, Structure};

    fn bytes(write: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
        let mut out = Vec::new();
        write(&mut out);
        out
    }

    fn told() -> Vec<ToParser<'static>> {
        let parts = vec![
            Replace { range: 0..0, text: "é" },
            Replace { range: 0..4, text: "" },
            Replace { range: 9..12, text: "abc" },
        ];
        vec![
            ToParser::Open {
                document: 7,
                revision: u64::MAX,
                language: Language::Rust,
                length: TEXT_MAX,
            },
            ToParser::Edit { document: 7, revision: 2, parts },
            ToParser::Show { document: 7, range: 3..90 },
            ToParser::Folds { document: 7 },
            ToParser::Around { document: 7, range: 3..3 },
            ToParser::Close { document: 7 },
            ToParser::Ask { document: 7, question: Question::Structure },
            ToParser::Ask { document: 7, question: Question::Names },
            ToParser::Ask { document: 7, question: Question::Errors },
        ]
    }

    fn answers() -> Vec<FromParser> {
        let span = |range, token| Span { range, token };
        let around = |node, brackets| FromParser::Around {
            document: 1,
            revision: 3,
            range: 5..5,
            around: Around { node, brackets },
        };
        let answered = |answer| FromParser::Answered { document: 1, revision: 3, answer };
        let item = |start| Item { range: start..start + 9, key: start + 2..start + 4 };
        let lists = vec![
            List { items: vec![item(0), item(9)], ordered: false, separator: None },
            List { items: vec![item(3)], ordered: true, separator: Some(',') },
        ];
        let defined =
            vec![Defined { at: 1..3, within: Some(0..0) }, Defined { at: 3..4, within: None }];
        let names = Names { defined, used: vec![3..4, 7..9] };
        vec![
            FromParser::Colored {
                document: 1,
                revision: 2,
                range: 10..90,
                spans: vec![span(10..12, Token::Key), span(12..90, Token::Address)],
            },
            FromParser::Folds { document: 1, revision: 2, folds: vec![0..90, 0..12, 40..50] },
            around(None, None),
            around(Some(1..9), None),
            around(None, Some((4..5, 5..6))),
            around(Some(1..9), Some((1..2, 8..9))),
            FromParser::Refused { document: 1, why: NoColors::OutOfStep },
            FromParser::Working,
            answered(Answer::none(Question::Structure)),
            answered(Answer::Structure(Some(Structure { lists, errors: 2 }))),
            answered(Answer::Names(Some(names))),
            answered(Answer::Errors(Some(3))),
        ]
    }

    #[test]
    fn each_message_reads_as_it_was_written_and_not_when_cut_or_longer() {
        for message in told() {
            let mut written = bytes(|out| message.write(out));
            assert_eq!(ToParser::read(&written), Ok(message));
            assert_eq!(ToParser::read(&written[..written.len() - 1]), Err(Malformed));
            written.push(0);
            assert_eq!(ToParser::read(&written), Err(Malformed));
        }
        for message in answers() {
            let mut written = bytes(|out| message.write(out));
            assert_eq!(FromParser::read(&written).as_ref(), Ok(&message));
            assert_eq!(FromParser::read(&written[..written.len() - 1]), Err(Malformed));
            written.push(0);
            assert_eq!(FromParser::read(&written), Err(Malformed));
        }
    }

    #[test]
    fn an_edit_whose_parts_overlap_or_are_no_text_is_none() {
        let edit =
            |parts| bytes(|out| ToParser::Edit { document: 1, revision: 1, parts }.write(out));
        let part = |range, text| Replace { range, text };
        for parts in [
            vec![part(4..6, "a"), part(5..7, "b")],
            vec![part(4..6, "a"), part(0..1, "b")],
            vec![part(Range { start: 6, end: 4 }, "a")],
        ] {
            assert_eq!(ToParser::read(&edit(parts)), Err(Malformed));
        }
        let mut no_text = edit(vec![part(0..0, "a")]);
        *no_text.last_mut().unwrap() = 0xff;
        assert_eq!(ToParser::read(&no_text), Err(Malformed));
    }

    #[test]
    fn a_count_that_the_message_has_no_room_for_takes_no_memory() {
        let mut edit = bytes(|out| {
            ToParser::Edit { document: 1, revision: 1, parts: vec![] }.write(out);
        });
        let at = edit.len() - 4;
        edit[at..].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(ToParser::read(&edit), Err(Malformed));
        let mut folds = bytes(|out| {
            FromParser::Folds { document: 1, revision: 1, folds: vec![] }.write(out);
        });
        let at = folds.len() - 4;
        folds[at..].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(FromParser::read(&folds), Err(Malformed));
    }

    #[test]
    fn a_parser_s_spans_are_in_order_apart_and_in_their_part() {
        let read = |spans: &[(usize, usize)], range: Range<usize>| {
            let span = |&(start, end): &_| Span { range: start..end, token: Token::Key };
            let spans = spans.iter().map(span).collect();
            let message = FromParser::Colored { document: 1, revision: 1, range, spans };
            FromParser::read(&bytes(|out| message.write(out)))
        };
        assert!(read(&[(2, 3), (3, 5)], 2..5).is_ok());
        for spans in [&[(2, 4), (3, 5)][..], &[(3, 3)], &[(1, 3)], &[(4, 6)], &[(3, 5), (2, 3)]] {
            assert_eq!(read(spans, 2..5), Err(Malformed), "{spans:?}");
        }
        assert_eq!(read(&[], 0..SHOWN_MAX + 1), Err(Malformed));
    }

    #[test]
    fn folds_are_in_order_and_brackets_apart() {
        let folds = FromParser::Folds { document: 1, revision: 1, folds: vec![4..9, 3..9] };
        assert_eq!(FromParser::read(&bytes(|out| folds.write(out))), Err(Malformed));
        let around = Around { node: None, brackets: Some((4..6, 5..7)) };
        let message = FromParser::Around { document: 1, revision: 1, range: 4..4, around };
        assert_eq!(FromParser::read(&bytes(|out| message.write(out))), Err(Malformed));
    }

    #[test]
    fn every_token_has_a_name_and_a_number_of_its_own() {
        for &token in Token::ALL {
            assert_eq!(Token::named(token.name()), Some(token));
            assert_eq!(Token::from_number(token as u8), Some(token));
        }
        assert_eq!(Token::named("text"), None);
        assert_eq!(Token::from_number(0), None);
    }
}
