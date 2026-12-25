// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Reading a trace, whoever wrote it.

use std::fmt;

use super::{
    Began, Call, Doing, Ended, Frame, Lost, PART_MOST, Part, Place, STACK_MOST, Span, TEXT_MOST,
    To, kind,
};

/// What is no trace: a reader stops there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Malformed(pub(super) &'static str);

impl fmt::Display for Malformed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for Malformed {}

const CUT_OFF: Malformed = Malformed("a part of it ends too soon");

/// Reads the parts of one trace, in order.
#[derive(Debug, Default)]
pub struct Reader {
    /// The time said last.
    time_ns: u64,
}

impl Reader {
    /// The part that `bytes` start with, and how many bytes it has; no part
    /// for one of a kind this version does not know. None if it is not
    /// whole: the same bytes are given again with more behind them.
    ///
    /// # Errors
    ///
    /// For what no writer writes. Nothing after it can be read.
    pub fn next<'a>(
        &mut self,
        bytes: &'a [u8],
    ) -> Result<Option<(Option<Part<'a>>, usize)>, Malformed> {
        let Some((&kind, rest)) = bytes.split_first() else { return Ok(None) };
        let mut fields = Fields(rest);
        let length = match fields.number() {
            Ok(length) => length,
            Err(CUT_OFF) => return Ok(None),
            Err(err) => return Err(err),
        };
        let length = usize::try_from(length).ok().filter(|&length| length <= PART_MOST);
        let length = length.ok_or(Malformed("a part of it is too long"))?;
        let Some(own) = fields.0.get(..length) else { return Ok(None) };
        let whole = bytes.len() - fields.0.len() + length;
        Ok(Some((self.part(kind, Fields(own))?, whole)))
    }

    fn part<'a>(&mut self, kind: u8, mut from: Fields<'a>) -> Result<Option<Part<'a>>, Malformed> {
        let part = match kind {
            kind::BEGAN => Part::Began(Began { unix_ms: from.number()?, data: from.is_set()? }),
            kind::ABOUT => Part::About(from.text(PART_MOST)?),
            kind::TEXT => Part::Text(from.text(TEXT_MOST)?),
            kind::STACK => {
                let (mut frames, mut last) = (Vec::new(), 0);
                while !from.0.is_empty() {
                    if frames.len() == STACK_MOST {
                        return Err(Malformed("a stack in it is too deep"));
                    }
                    frames.push(from.way(&mut last)?);
                }
                Part::Stack(frames)
            }
            kind::PLACE => Part::Place(Place {
                address: from.number()?,
                file: from.small()?,
                line: from.small()?,
            }),
            kind::PROCESS => Part::Process {
                process: from.number()?,
                parent: from.number()?,
                name: from.small()?,
            },
            kind::THREAD => Part::Thread {
                thread: from.number()?,
                process: from.number()?,
                name: from.small()?,
            },
            kind::CALL => Part::Call(Call {
                start_ns: from.way(&mut self.time_ns)?,
                thread: from.number()?,
                took_ns: from.number()?,
                waited_ns: from.number()?,
                name: from.small()?,
                to: To::of(from.number()?),
                subject: from.small()?,
                amount: from.number()?,
                error: from.small()?,
                stack: from.small()?,
            }),
            kind::DATA => {
                let input = usize::try_from(from.number()?).map_err(|_| CUT_OFF)?;
                let (input, output) = from.0.split_at_checked(input).ok_or(CUT_OFF)?;
                Part::Data { input, output }
            }
            kind::SPAN => Part::Span(Span {
                start_ns: from.way(&mut self.time_ns)?,
                thread: from.number()?,
                took_ns: from.number()?,
                doing: Doing::of(from.number()?),
                name: from.small()?,
                file: from.small()?,
                line: from.small()?,
                by_person: from.is_set()?,
                frame: from.number()?,
            }),
            kind::FRAME => Part::Frame(Frame {
                start_ns: from.way(&mut self.time_ns)?,
                thread: from.number()?,
                took_ns: from.number()?,
                number: from.number()?,
                due_ns: from.number()?,
                shown_ns: from.number()?,
                refresh_ns: from.number()?,
            }),
            kind::LOST => Part::Lost {
                time_ns: from.way(&mut self.time_ns)?,
                what: if from.is_set()? { Lost::Marks } else { Lost::Calls },
                count: from.number()?,
            },
            kind::ENDED => Part::Ended(Ended {
                time_ns: from.way(&mut self.time_ns)?,
                code: i32::try_from(unzigzag(from.number()?))
                    .map_err(|_| Malformed("the app's end in it is none"))?,
                ran_ns: from.number()?,
                spent_ns: from.number()?,
            }),
            _ => return Ok(None),
        };
        Ok(Some(part))
    }
}

/// The fields of a part that are not read yet.
struct Fields<'a>(&'a [u8]);

impl<'a> Fields<'a> {
    fn number(&mut self) -> Result<u64, Malformed> {
        let mut value = 0;
        for (at, &byte) in self.0.iter().enumerate() {
            // Ten bytes have 70 bits, of which 64 are the number's.
            if at == 9 && byte > 1 {
                return Err(Malformed("a number in it has no end"));
            }
            value |= u64::from(byte & 0x7f) << (7 * at);
            if byte & 0x80 == 0 {
                self.0 = &self.0[at + 1..];
                return Ok(value);
            }
        }
        Err(CUT_OFF)
    }

    /// A number of a text, a stack or a line.
    fn small(&mut self) -> Result<u32, Malformed> {
        u32::try_from(self.number()?).map_err(|_| Malformed("a number in it is too large"))
    }

    fn is_set(&mut self) -> Result<bool, Malformed> {
        Ok(self.number()? != 0)
    }

    /// The number that is said by the way from `last`, which it then is.
    fn way(&mut self, last: &mut u64) -> Result<u64, Malformed> {
        *last = last.wrapping_add(unzigzag(self.number()?).cast_unsigned());
        Ok(*last)
    }

    /// The rest, as a text of `most` bytes at most.
    fn text(&mut self, most: usize) -> Result<&'a str, Malformed> {
        let text = std::str::from_utf8(self.0).ok().filter(|text| text.len() <= most);
        text.ok_or(Malformed("a text in it is none"))
    }
}

/// The number [`super::write`]'s `zigzag` made `value` of.
fn unzigzag(value: u64) -> i64 {
    (value >> 1).cast_signed() ^ -(value & 1).cast_signed()
}
