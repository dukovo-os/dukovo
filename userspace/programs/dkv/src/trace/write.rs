// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Writing a trace.

use super::{Call, Ended, Frame, PART_MOST, Part, Place, STACK_MOST, Span, TEXT_MOST, kind};

/// The most of each side of a call's data that is written: both fit in a
/// part with their lengths.
const DATA_MOST: usize = PART_MOST / 2 - 16;

/// Writes the parts of one trace, in order.
#[derive(Debug, Default)]
pub struct Writer {
    bytes: Vec<u8>,
    /// The fields of the part that is written.
    fields: Vec<u8>,
    /// The time said last.
    time_ns: u64,
}

impl Writer {
    /// Adds `part`. A text, a stack or data that is longer than a reader
    /// takes is cut.
    pub fn put(&mut self, part: &Part<'_>) {
        self.fields.clear();
        let kind = self.fields_of(part);
        self.bytes.push(kind);
        number(&mut self.bytes, self.fields.len() as u64);
        self.bytes.append(&mut self.fields);
    }

    /// How many bytes were written and not taken.
    #[must_use]
    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    /// Whether there are none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    /// What was written since this was called last.
    pub fn take(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.bytes)
    }

    /// Writes the fields of `part` and gives its kind.
    fn fields_of(&mut self, part: &Part<'_>) -> u8 {
        match part {
            Part::Began(began) => {
                self.numbers(&[began.unix_ms, began.data.into()]);
                kind::BEGAN
            }
            Part::About(text) => {
                self.fields.extend_from_slice(cut(text, PART_MOST).as_bytes());
                kind::ABOUT
            }
            Part::Text(text) => {
                self.fields.extend_from_slice(cut(text, TEXT_MOST).as_bytes());
                kind::TEXT
            }
            Part::Stack(frames) => {
                // Each address by the way from the one before, as most are
                // near each other.
                let mut last = 0;
                for &frame in frames.iter().take(STACK_MOST) {
                    way(&mut self.fields, &mut last, frame);
                }
                kind::STACK
            }
            Part::Place(Place { address, file, line }) => {
                self.numbers(&[*address, (*file).into(), (*line).into()]);
                kind::PLACE
            }
            Part::Process { process, parent, name } => {
                self.numbers(&[*process, *parent, (*name).into()]);
                kind::PROCESS
            }
            Part::Thread { thread, process, name } => {
                self.numbers(&[*thread, *process, (*name).into()]);
                kind::THREAD
            }
            Part::Call(call) => {
                self.call(call);
                kind::CALL
            }
            Part::Data { input, output } => {
                let input = &input[..input.len().min(DATA_MOST)];
                self.numbers(&[input.len() as u64]);
                self.fields.extend_from_slice(input);
                self.fields.extend_from_slice(&output[..output.len().min(DATA_MOST)]);
                kind::DATA
            }
            Part::Span(span) => {
                self.span(span);
                kind::SPAN
            }
            Part::Frame(frame) => {
                self.frame(frame);
                kind::FRAME
            }
            Part::Lost { time_ns, what, count } => {
                self.time(*time_ns);
                self.numbers(&[*what as u64, *count]);
                kind::LOST
            }
            Part::Ended(Ended { time_ns, code, ran_ns, spent_ns }) => {
                self.time(*time_ns);
                self.numbers(&[zigzag((*code).into()), *ran_ns, *spent_ns]);
                kind::ENDED
            }
        }
    }

    fn call(&mut self, call: &Call) {
        self.time(call.start_ns);
        self.numbers(&[
            call.thread,
            call.took_ns,
            call.waited_ns,
            call.name.into(),
            call.to as u64,
            call.subject.into(),
            call.amount,
            call.error.into(),
            call.stack.into(),
        ]);
    }

    fn span(&mut self, span: &Span) {
        self.time(span.start_ns);
        self.numbers(&[
            span.thread,
            span.took_ns,
            span.doing as u64,
            span.name.into(),
            span.file.into(),
            span.line.into(),
            span.by_person.into(),
            span.frame,
        ]);
    }

    fn frame(&mut self, frame: &Frame) {
        self.time(frame.start_ns);
        self.numbers(&[
            frame.thread,
            frame.took_ns,
            frame.number,
            frame.due_ns,
            frame.shown_ns,
            frame.refresh_ns,
        ]);
    }

    fn time(&mut self, time_ns: u64) {
        way(&mut self.fields, &mut self.time_ns, time_ns);
    }

    fn numbers(&mut self, numbers: &[u64]) {
        for &value in numbers {
            number(&mut self.fields, value);
        }
    }
}

/// The start of `text`, `most` bytes at most.
fn cut(text: &str, most: usize) -> &str {
    &text[..text.floor_char_boundary(most)]
}

/// Writes how far `to` is from `last`, which it then is.
fn way(bytes: &mut Vec<u8>, last: &mut u64, to: u64) {
    number(bytes, zigzag(to.wrapping_sub(*last).cast_signed()));
    *last = to;
}

/// `value` as a number that is small for one near 0 on either side.
fn zigzag(value: i64) -> u64 {
    (value << 1 ^ value >> 63).cast_unsigned()
}

/// Writes `value`, seven bits a byte, each but the last with its high bit
/// set.
fn number(bytes: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        bytes.push(value as u8 | 0x80);
        value >>= 7;
    }
    bytes.push(value as u8);
}
