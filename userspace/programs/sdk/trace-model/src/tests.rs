// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the tests of the model build traces with.

use dkv::trace::{self, Began, HEAD, Part, Writer};

use super::{Call, Doing, Frame, Span, To, Trace, read};

/// The thread that builds windows and the one that draws them.
pub(crate) const WINDOWS: u64 = 10;
pub(crate) const DRAWING: u64 = 11;

/// A trace of `texts` and `parts`, whose first thread is [`WINDOWS`].
pub(crate) fn trace(texts: &[&str], parts: &[Part<'_>]) -> Trace {
    let mut writer = Writer::default();
    writer.put(&Part::Began(Began::default()));
    writer.put(&Part::Process { process: WINDOWS, parent: 0, name: 0 });
    for thread in [WINDOWS, DRAWING] {
        writer.put(&Part::Thread { thread, process: WINDOWS, name: 0 });
    }
    texts.iter().for_each(|text| writer.put(&Part::Text(text)));
    parts.iter().for_each(|part| writer.put(part));
    read(&[HEAD, &writer.take()].concat()[..]).unwrap()
}

/// A call on [`WINDOWS`] to `to`, of the texts `name` and `subject`.
pub(crate) fn call(
    to: To,
    [name, subject]: [u32; 2],
    start_ns: u64,
    took_ns: u64,
) -> Part<'static> {
    let thread = WINDOWS;
    Part::Call(trace::Call { thread, to, name, subject, start_ns, took_ns, ..Default::default() })
}

/// A span on [`WINDOWS`].
pub(crate) fn span(doing: Doing, start_ns: u64, took_ns: u64) -> Part<'static> {
    let thread = WINDOWS;
    Part::Span(trace::Span { thread, doing, start_ns, took_ns, ..Default::default() })
}

/// A frame that was drawn on [`DRAWING`] and shown when it was due.
pub(crate) fn frame(number: u64, start_ns: u64, took_ns: u64) -> trace::Frame {
    let refresh_ns = 1000;
    let due_ns = start_ns + 2 * refresh_ns;
    let thread = DRAWING;
    trace::Frame { number, thread, start_ns, took_ns, due_ns, shown_ns: due_ns, refresh_ns }
}

#[test]
fn a_thing_takes_little_memory() {
    // An hour of an app is some million calls.
    assert_eq!(size_of::<Call>(), 56);
    assert!(size_of::<Span>() <= 48 && size_of::<Frame>() <= 64);
}
