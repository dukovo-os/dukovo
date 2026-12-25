// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use dkv::trace::{self, Part};

use super::{Advice, HOLD_NS, Held, OPENS_LEAST, READ_MOST, READS_LEAST};
use crate::tests::{DRAWING, WINDOWS, call, frame, span, trace};
use crate::{Doing, Thing, To, read, sample};

const MS: u64 = 1_000_000;

/// The texts of the calls below, by their numbers.
const TEXTS: [&str; 7] = [
    "file.read",
    "file.write",
    "directory.open",
    "address_space.futex_wait",
    "/notes.db",
    "docd",
    "file.send",
];
const READ: u32 = 1;
const WRITE: u32 = 2;
const OPEN: u32 = 3;
const FUTEX: u32 = 4;
const NOTES: u32 = 5;
const DOCD: u32 = 6;
const SEND: u32 = 7;

/// What is advised for the first span of `parts`.
fn advised(parts: &[Part<'_>]) -> Vec<Advice> {
    trace(&TEXTS, parts).advice(Thing::Span(0))
}

/// What is advised for a `doing` of `took` that makes one call.
fn with_call(doing: Doing, took: u64, made: Part<'static>) -> Vec<Advice> {
    advised(&[made, span(doing, 0, took)])
}

#[test]
fn a_file_read_in_run_holds_up_the_window() {
    let read = |took| call(To::File, [READ, NOTES], 5, took);
    let file = |held, wrote| vec![Advice::File { held, wrote }];
    assert_eq!(with_call(Doing::Command, 9 * MS, read(HOLD_NS)), file(Held::Run, false));
    assert_eq!(with_call(Doing::View, 9 * MS, read(HOLD_NS)), file(Held::View, false));
    let wrote = call(To::File, [WRITE, NOTES], 5, HOLD_NS);
    assert_eq!(with_call(Doing::Command, 9 * MS, wrote), file(Held::Run, true));
    // One that nobody could see.
    assert_eq!(with_call(Doing::Command, 9 * MS, read(HOLD_NS - 1)), []);
    // In a layout, which is not the app's own.
    assert_eq!(with_call(Doing::Layout, 9 * MS, read(HOLD_NS)), []);
}

#[test]
fn a_file_read_beside_the_window_holds_up_nothing() {
    let on = |thread, took_ns| {
        let read = trace::Call { thread, took_ns, name: READ, to: To::File, ..Default::default() };
        let own = trace::Span { thread, took_ns: took_ns + 5, ..Default::default() };
        [Part::Call(read), Part::Span(own)]
    };
    let [read, own] = on(99, 500 * MS);
    let on_a_task = trace(&TEXTS, &[read, own, span(Doing::Turn, 0, 5)]);
    assert_eq!(on_a_task.advice(Thing::Span(0)), []);
    assert_eq!(on_a_task.advice(Thing::Call(0)), []);
    let [read, own] = on(DRAWING, 500 * MS);
    let draws = Part::Span(trace::Span {
        thread: DRAWING,
        doing: Doing::Draw,
        start_ns: 600 * MS,
        took_ns: 5,
        ..Default::default()
    });
    assert_eq!(trace(&TEXTS, &[read, own, draws]).advice(Thing::Call(0)), []);
}

#[test]
fn what_a_call_lay_in_says_whom_it_held_up() {
    // The span of the app's own is in the command, and a view in a command
    // is a view.
    let parts = [
        call(To::File, [READ, NOTES], 5, 3 * MS),
        span(Doing::Own, 4, 4 * MS),
        call(To::File, [READ, NOTES], 5 * MS, 3 * MS),
        span(Doing::View, 5 * MS - 10, 4 * MS),
        span(Doing::Command, 2, 12 * MS),
        span(Doing::Turn, 0, 13 * MS),
        Part::Frame(frame(1, 13 * MS, MS)),
    ];
    let trace = trace(&TEXTS, &parts);
    let run = [Advice::File { held: Held::Run, wrote: false }];
    let view = [Advice::File { held: Held::View, wrote: false }];
    assert_eq!(trace.advice(Thing::Call(0)), run);
    assert_eq!(trace.advice(Thing::Wait(0)), run);
    assert_eq!(trace.advice(Thing::Call(1)), view);
    // Of the frame and the turn, it is the command that is told of.
    for thing in [Thing::Frame(0), Thing::Span(0), Thing::Span(1), Thing::Span(2)] {
        assert_eq!(trace.advice(thing), run, "{thing:?}");
    }
    assert_eq!(trace.advice(Thing::Span(3)), view);
}

#[test]
fn a_service_asked_or_a_wait_in_run_holds_up_the_window() {
    let asked = |to| call(to, [SEND, DOCD], 5, HOLD_NS);
    let whom = vec![Advice::Asked { held: Held::Run, whom: DOCD }];
    assert_eq!(with_call(Doing::Command, 3 * MS, asked(To::Service)), whom);
    assert_eq!(with_call(Doing::Command, 3 * MS, asked(To::Network)), whom);
    // The desktop is who the window is shown by.
    assert_eq!(with_call(Doing::Command, 3 * MS, asked(To::Desktop)), []);
    let waits = |took| call(To::Wait, [FUTEX, 0], 5, took);
    let waited = vec![Advice::Waited { held: Held::Run, call: FUTEX }];
    assert_eq!(with_call(Doing::Command, 3 * MS, waits(HOLD_NS)), waited);
    assert_eq!(with_call(Doing::Command, 3 * MS, waits(HOLD_NS - 1)), []);
    // Between two turns, waiting is what the thread is there for.
    assert_eq!(with_call(Doing::Turn, 3 * MS, waits(HOLD_NS)), []);
}

#[test]
fn a_command_that_works_longer_than_a_picture_shows_holds_up_the_window() {
    // No frame says how long that is: 60 a second.
    let took_ns = 16_666_667;
    let worked = vec![Advice::Worked { held: Held::Run, took_ns }];
    assert_eq!(advised(&[span(Doing::Command, 0, took_ns)]), worked);
    assert_eq!(advised(&[span(Doing::Command, 0, took_ns - 1)]), []);
    // What it waited is no work, and not worth a word of its own here.
    let waited = Part::Call(trace::Call {
        thread: WINDOWS,
        took_ns: MS,
        waited_ns: MS,
        name: SEND,
        to: To::Desktop,
        ..Default::default()
    });
    assert_eq!(advised(&[waited, span(Doing::Command, 0, took_ns)]), []);
}

#[test]
fn many_small_reads_of_one_file_are_better_a_few_large_ones() {
    let reads = |count: u64, amount, file| -> Vec<Part<'static>> {
        let one = |start_ns| {
            let subject = file;
            let thread = 99;
            let (name, to) = (READ, To::File);
            Part::Call(trace::Call {
                thread,
                start_ns,
                took_ns: 1,
                name,
                to,
                subject,
                amount,
                ..Default::default()
            })
        };
        let own = trace::Span { thread: 99, took_ns: 1000, ..Default::default() };
        (0..count).map(one).chain([Part::Span(own)]).collect()
    };
    let small = Advice::SmallReads { file: NOTES, count: READS_LEAST, each: READ_MOST };
    assert_eq!(advised(&reads(READS_LEAST, READ_MOST, NOTES)), [small]);
    assert_eq!(advised(&reads(READS_LEAST - 1, READ_MOST, NOTES)), []);
    assert_eq!(advised(&reads(READS_LEAST, READ_MOST + 1, NOTES)), []);
    // Not known which file: they may be of many.
    assert_eq!(advised(&reads(READS_LEAST, READ_MOST, 0)), []);
    // Reads that give nothing are asked for by an end.
    assert_eq!(advised(&reads(READS_LEAST, 0, NOTES)), []);
}

#[test]
fn a_file_opened_again_and_again_is_better_held_open() {
    let opens = |count: u64, error| -> Vec<Part<'static>> {
        let one = |start_ns| {
            Part::Call(trace::Call {
                thread: WINDOWS,
                start_ns,
                took_ns: 1,
                name: OPEN,
                to: To::File,
                subject: NOTES,
                error,
                ..Default::default()
            })
        };
        (0..count).map(one).chain([span(Doing::Own, 0, 1000)]).collect()
    };
    let opened = Advice::Opened { file: NOTES, count: OPENS_LEAST };
    assert_eq!(advised(&opens(OPENS_LEAST, 0)), [opened]);
    assert_eq!(advised(&opens(OPENS_LEAST - 1, 0)), []);
    // It is not there, and is waited for.
    assert_eq!(advised(&opens(OPENS_LEAST, 1)), []);
}

#[test]
fn the_notes_are_told_of_the_file_they_read_in_run() {
    let trace = read(&sample::bytes()[..]).unwrap();
    let (late, _) = trace.late().next().unwrap();
    let Thing::Frame(at) = late else { panic!() };
    let advice = [Advice::File { held: Held::Run, wrote: false }];
    assert_eq!(trace.advice(late), advice);
    assert_eq!(trace.advice(trace.cause(at).unwrap()), advice);
    assert_eq!(trace.advice(Thing::Frame(3)), []);
}
