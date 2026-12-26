// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A trace as Perfetto and Chrome read it: the "Trace Event Format", as a
//! JSON object.
//!
//! - Calls and spans are complete events (`X`), which nest by their times
//!   on each thread.
//! - Frames overlap, so they are asynchronous events (`b`, `e`) with the
//!   frame's number as ID.
//! - The names of processes and threads are metadata (`M`).
//! - A loss is an instant event (`i`) that holds for everything.
//!
//! The format counts time in microseconds, of which it takes fractions.

use std::fmt;
use std::io::{self, Write};

use super::{Doing, Lost, Time, Timed, To, Trace};

/// Nanoseconds as microseconds with three digits after the point.
struct Micros(u64);

impl fmt::Display for Micros {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{:03}", self.0 / 1000, self.0 % 1000)
    }
}

/// A text as JSON has it.
struct Json<'a>(&'a str);

impl fmt::Display for Json<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&serde_json::to_string(self.0).map_err(|_| fmt::Error)?)
    }
}

/// Which kind of thing an event is, by which its viewers sort and color.
fn category(to: To) -> &'static str {
    match to {
        To::System => "system",
        To::File => "file",
        To::Service => "service",
        To::Network => "network",
        To::Desktop => "desktop",
        To::Wait => "wait",
    }
}

fn doing(doing: Doing) -> &'static str {
    match doing {
        Doing::Own => "span",
        Doing::Turn => "turn",
        Doing::Command => "command",
        Doing::View => "view",
        Doing::Layout => "layout",
        Doing::Paint => "paint",
        Doing::Draw => "draw",
    }
}

/// Writes `trace` to `out`.
///
/// # Errors
///
/// When it cannot be written.
pub fn write(trace: &Trace, out: impl Write) -> io::Result<()> {
    let mut out = io::BufWriter::with_capacity(1 << 20, out);
    let about = &trace.about;
    write!(
        out,
        "{{\"displayTimeUnit\":\"ms\",\"otherData\":{{\"app\":{},\"version\":{},\"system\":{}}},\n\
         \"traceEvents\":[",
        Json(&about.name),
        Json(&about.version),
        Json(&about.system),
    )?;
    // There is always one: the name of the app, for its first process.
    let app = trace.processes.first().map_or(0, |process| process.number);
    write!(
        out,
        "\n{{\"ph\":\"M\",\"name\":\"process_labels\",\"pid\":{app},\"tid\":{app},\
         \"args\":{{\"labels\":{}}}}}",
        Json(&about.name),
    )?;
    for process in &trace.processes {
        let (number, name) = (process.number, Json(trace.text(process.name)));
        write!(
            out,
            ",\n{{\"ph\":\"M\",\"name\":\"process_name\",\"pid\":{number},\"tid\":{number},\
             \"args\":{{\"name\":{name}}}}}",
        )?;
    }
    for (thread, at) in trace.threads.iter().zip(0..) {
        let (name, _) = trace.thread_name(at);
        write!(
            out,
            ",\n{{\"ph\":\"M\",\"name\":\"thread_name\",\"pid\":{},\"tid\":{},\
             \"args\":{{\"name\":{}}}}}",
            thread.process,
            thread.number,
            Json(name),
        )?;
    }
    let on = |out: &mut io::BufWriter<_>, thread: u32| {
        let thread = trace.threads.get(thread as usize);
        let (process, number) = thread.map_or((0, 0), |thread| (thread.process, thread.number));
        write!(out, ",\"pid\":{process},\"tid\":{number}")
    };
    let when = |out: &mut io::BufWriter<_>, time: Time| {
        let (start, took) = (Micros(time.start), Micros(time.end - time.start));
        write!(out, ",\"ts\":{start},\"dur\":{took}")
    };
    for span in &trace.spans {
        let kind = doing(span.doing);
        let name = Some(trace.text(span.name)).filter(|name| !name.is_empty()).unwrap_or(kind);
        write!(out, ",\n{{\"ph\":\"X\",\"name\":{},\"cat\":\"{kind}\"", Json(name))?;
        on(&mut out, span.thread)?;
        when(&mut out, span.time())?;
        out.write_all(b",\"args\":{")?;
        if span.line > 0 {
            let from = format!("{}:{}", trace.text(span.file), span.line);
            write!(out, "\"from\":{}", Json(&from))?;
        }
        out.write_all(b"}}")?;
    }
    for call in &trace.calls {
        let (name, kind) = (Json(trace.text(call.name)), category(call.to));
        write!(out, ",\n{{\"ph\":\"X\",\"name\":{name},\"cat\":\"{kind}\"")?;
        on(&mut out, call.thread)?;
        when(&mut out, call.time())?;
        write!(out, ",\"args\":{{\"waited_us\":{}", Micros(call.waited_ns))?;
        if call.subject != 0 {
            write!(out, ",\"to\":{}", Json(trace.text(call.subject)))?;
        }
        if call.amount != 0 {
            write!(out, ",\"bytes\":{}", call.amount)?;
        }
        if call.error != 0 {
            write!(out, ",\"error\":{}", Json(trace.text(call.error)))?;
        }
        if let Some(place) = trace.origin(call.stack) {
            write!(out, ",\"from\":{}", Json(&format!("{}:{}", place.file, place.line)))?;
        }
        out.write_all(b"}}")?;
    }
    for frame in &trace.frames {
        let name = if frame.missed > 0 { "Late frame" } else { "Frame" };
        let time = frame.time();
        for (phase, at) in [("b", time.start), ("e", time.end)] {
            write!(
                out,
                ",\n{{\"ph\":\"{phase}\",\"cat\":\"frame\",\"name\":\"{name}\",\"id\":\"{:#x}\"",
                frame.number,
            )?;
            on(&mut out, frame.thread)?;
            write!(out, ",\"ts\":{}", Micros(at))?;
            if phase == "b" {
                write!(out, ",\"args\":{{\"missed\":{}}}", frame.missed)?;
            }
            out.write_all(b"}")?;
        }
    }
    for loss in &trace.losses {
        let what = match loss.what {
            Lost::Calls => "calls lost",
            Lost::Marks => "marks lost",
        };
        write!(
            out,
            ",\n{{\"ph\":\"i\",\"s\":\"g\",\"name\":\"{what}\",\"cat\":\"lost\",\"pid\":{app},\
             \"tid\":{app},\"ts\":{},\"args\":{{\"at_least\":{}}}}}",
            Micros(loss.time_ns),
            loss.count,
        )?;
    }
    out.write_all(b"\n]}\n")?;
    out.flush()
}

#[cfg(test)]
mod tests;
