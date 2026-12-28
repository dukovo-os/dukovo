// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! From the bytes of a trace to a [`Trace`].

use std::collections::HashMap;
use std::io;

use dkv::trace::{HEAD, Part, Reader};

use super::{
    About, CALLS_MOST, Call, DATA_MOST, FRAMES_MOST, Frame, LOSSES_MOST, Loss, Lost, Malformed,
    NAMED_MOST, Process, SPANS_MOST, Span, THREADS_MOST, Thread, Timed, Trace, lanes, late,
};

/// How much of a file is read at once.
const READ: usize = 1 << 20;

/// Takes in a trace.
#[derive(Debug, Default)]
pub struct Loader {
    reader: Reader,
    trace: Trace,
    /// What came of a part that is not whole yet.
    rest: Vec<u8>,
    /// The place of each thread in [`Trace::threads`], by its number.
    threads: HashMap<u64, u32>,
    /// How many bytes of data are kept.
    data: usize,
    /// How many calls, and how many marks, were left out as there were too
    /// many.
    left_out: [u64; 2],
}

/// Reads the trace in `file`, which starts as the file of one does.
///
/// # Errors
///
/// When it cannot be read, or is no trace. A file that ends in the middle
/// of a part, as after a copy that was broken off, is read up to there.
pub fn read(file: impl io::Read) -> io::Result<Trace> {
    Ok(begin(file)?.finish())
}

/// Reads what is in `file` as [`read`] does, for a trace that more is to
/// come of.
///
/// # Errors
///
/// As for [`read`].
pub fn begin(mut file: impl io::Read) -> io::Result<Loader> {
    let no_trace = |why: Malformed| io::Error::new(io::ErrorKind::InvalidData, why);
    let mut head = [0; HEAD.len()];
    let head_read = file.read_exact(&mut head);
    if head != HEAD {
        head_read.or_else(|err| match err.kind() {
            io::ErrorKind::UnexpectedEof => Ok(()),
            _ => Err(err),
        })?;
        return Err(io::Error::new(io::ErrorKind::InvalidData, "it is not a trace of an app"));
    }
    let mut loader = Loader::default();
    let mut buffer = vec![0; READ];
    loop {
        match file.read(&mut buffer) {
            Ok(0) => return Ok(loader),
            Ok(length) => loader.push(&buffer[..length]).map_err(no_trace)?,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
            Err(err) => return Err(err),
        }
    }
}

impl Loader {
    /// Takes in the next `bytes` of the parts, which may end within one.
    ///
    /// # Errors
    ///
    /// For what is no part of a trace. What came before stays good.
    pub fn push(&mut self, bytes: &[u8]) -> Result<(), Malformed> {
        let mut rest = std::mem::take(&mut self.rest);
        // What was left over is less than a part, so most of `bytes` is read
        // where it is.
        let bytes = if rest.is_empty() {
            bytes
        } else {
            rest.extend_from_slice(bytes);
            &rest
        };
        let mut at = 0;
        while let Some((part, length)) = self.reader.next(&bytes[at..])? {
            if let Some(part) = part {
                self.part(&part);
            }
            at += length;
        }
        self.rest = bytes[at..].to_vec();
        Ok(())
    }

    /// The number of the last text so far.
    #[must_use]
    pub fn last_text(&self) -> u32 {
        self.trace.texts.len() as u32
    }

    /// The addresses of the program in the stacks so far, each once.
    #[must_use]
    pub fn addresses(&self) -> Vec<u64> {
        self.trace.addresses()
    }

    /// The trace of all that came.
    #[must_use]
    pub fn finish(self) -> Trace {
        let Loader { mut trace, left_out, .. } = self;
        let last = |of: Option<u64>| of.unwrap_or(0);
        let ends = [
            last(trace.calls.iter().map(|call| call.time().end).max()),
            last(trace.spans.iter().map(|span| span.time().end).max()),
            last(trace.frames.iter().map(|f| f.time().end.max(f.shown_ns).max(f.due_ns)).max()),
            last(trace.ended.map(|ended| ended.time_ns)),
        ];
        trace.end_ns = ends.into_iter().max().unwrap_or(0);
        for (what, count) in [Lost::Calls, Lost::Marks].into_iter().zip(left_out) {
            if count > 0 {
                trace.losses.push(Loss { time_ns: trace.end_ns, what, count });
            }
        }
        // They come in the order of their ends. The data is found by the
        // place of its call, so that goes along.
        let mut order: Vec<u32> = (0..trace.calls.len() as u32).collect();
        if !trace.calls.is_sorted_by_key(|call| call.start_ns) {
            order.sort_by_key(|&at| trace.calls[at as usize].start_ns);
            trace.calls = order.iter().map(|&at| trace.calls[at as usize]).collect();
            if !trace.data.is_empty() {
                let mut data = std::mem::take(&mut trace.data);
                let moved = order.iter().enumerate();
                trace.data =
                    moved.filter_map(|(to, from)| Some((to as u32, data.remove(from)?))).collect();
            }
        }
        trace.spans.sort_by_key(|span| (span.start_ns, u64::MAX - span.took_ns));
        trace.frames.sort_by_key(|frame| frame.start_ns);
        trace.losses.sort_by_key(|loss| loss.time_ns);
        late::join(&mut trace);
        let innermost = |frames: &[u64]| {
            let lines = frames.iter().find_map(|address| trace.places.get(address));
            lines.and_then(|lines| lines.first()).copied().unwrap_or_default()
        };
        trace.origins = trace.stacks.iter().map(|frames| innermost(frames)).collect();
        trace.lanes = lanes::Lanes::of(&trace);
        trace
    }

    fn part(&mut self, part: &Part<'_>) {
        let trace = &mut self.trace;
        match part {
            Part::Began(began) => trace.began = *began,
            Part::About(text) => trace.about = About::read(text),
            // A number past the last that is kept names nothing.
            Part::Text(text) => keep(&mut trace.texts, NAMED_MOST, (*text).into()),
            Part::Stack(frames) => {
                keep(&mut trace.stacks, NAMED_MOST, frames.as_slice().into());
            }
            Part::Place(place) => {
                let has_file = (1..=trace.texts.len()).contains(&(place.file as usize));
                if has_file && trace.places.len() < NAMED_MOST {
                    let lines = trace.places.entry(place.address).or_default();
                    // As many as a stack has addresses.
                    keep(lines, dkv::trace::STACK_MOST, (place.file, place.line));
                }
            }
            Part::Process { process, parent, name } => {
                let process = Process { number: *process, parent: *parent, name: *name };
                match trace.processes.iter_mut().find(|known| known.number == process.number) {
                    Some(known) => *known = process,
                    None => keep(&mut trace.processes, THREADS_MOST, process),
                }
            }
            Part::Thread { thread, process, name } => {
                let at = self.thread(*thread);
                if let Some(known) = self.trace.threads.get_mut(at as usize) {
                    known.process = *process;
                    known.name = if *name == 0 { known.name } else { *name };
                }
            }
            Part::Call(call) => {
                let thread = self.thread(call.thread);
                if self.trace.calls.len() >= CALLS_MOST {
                    self.left_out[0] += 1;
                    return;
                }
                self.trace.calls.push(Call {
                    start_ns: call.start_ns,
                    took_ns: call.took_ns,
                    waited_ns: call.waited_ns.min(call.took_ns),
                    amount: call.amount,
                    thread,
                    name: call.name,
                    subject: call.subject,
                    error: call.error,
                    stack: call.stack,
                    to: call.to,
                });
            }
            // That of a call that was left out goes with it.
            Part::Data { .. } if self.left_out[0] > 0 => {}
            Part::Data { input, output } => {
                let more = input.len() + output.len();
                let call = trace.calls.len().checked_sub(1);
                if let Some(call) = call.filter(|_| self.data + more <= DATA_MOST) {
                    self.data += more;
                    trace.data.insert(call as u32, ((*input).into(), (*output).into()));
                }
            }
            Part::Span(span) => {
                let thread = self.thread(span.thread);
                if self.trace.spans.len() >= SPANS_MOST {
                    self.left_out[1] += 1;
                    return;
                }
                self.trace.spans.push(Span {
                    start_ns: span.start_ns,
                    took_ns: span.took_ns,
                    frame: span.frame,
                    thread,
                    name: span.name,
                    file: span.file,
                    line: span.line,
                    doing: span.doing,
                    by_person: span.by_person,
                });
            }
            Part::Frame(frame) => {
                let thread = self.thread(frame.thread);
                if self.trace.frames.len() >= FRAMES_MOST {
                    self.left_out[1] += 1;
                    return;
                }
                self.trace.frames.push(Frame {
                    start_ns: frame.start_ns,
                    took_ns: frame.took_ns,
                    built_ns: frame.start_ns,
                    number: frame.number,
                    due_ns: frame.due_ns,
                    shown_ns: frame.shown_ns,
                    refresh_ns: frame.refresh_ns,
                    thread,
                    missed: 0,
                });
            }
            Part::Lost { time_ns, what, count } => {
                let loss = Loss { time_ns: *time_ns, what: *what, count: *count };
                let is_full = trace.losses.len() >= LOSSES_MOST;
                match trace.losses.last_mut().filter(|last| is_full && last.what == loss.what) {
                    Some(last) => last.count = last.count.saturating_add(loss.count),
                    None => keep(&mut trace.losses, LOSSES_MOST, loss),
                }
            }
            Part::Ended(ended) => trace.ended = Some(*ended),
            _ => {}
        }
    }

    /// The place of the thread of the number `number`, which has one from now
    /// on. All that are too many share the last.
    fn thread(&mut self, number: u64) -> u32 {
        if let Some(&at) = self.threads.get(&number) {
            return at;
        }
        let threads = &mut self.trace.threads;
        if threads.len() >= THREADS_MOST {
            return threads.len() as u32 - 1;
        }
        let at = threads.len() as u32;
        threads.push(Thread { number, ..Thread::default() });
        self.threads.insert(number, at);
        at
    }
}

/// Puts `thing` behind the others, unless there are `most`.
fn keep<T>(things: &mut Vec<T>, most: usize, thing: T) {
    if things.len() < most {
        things.push(thing);
    }
}

#[cfg(test)]
mod tests;
