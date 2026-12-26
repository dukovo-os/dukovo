// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use dkv::trace::Part;

use super::{Block, Chosen, Group, Sum};
use crate::lanes::What;
use crate::tests::{WINDOWS, call, frame, span, trace};
use crate::{Doing, Place, Thing, To, Trace, read, sample};

fn notes() -> Trace {
    read(&sample::bytes()[..]).unwrap()
}

/// The late frame of the notes.
fn late(trace: &Trace) -> u32 {
    trace.frames.iter().position(|frame| frame.missed > 0).unwrap() as u32
}

/// What the row `row` of `block` shows, by name or by what it is.
fn row(trace: &Trace, block: &Block, row: usize) -> Vec<String> {
    let mut names = Vec::new();
    for part in &block.parts {
        let nest = trace.lanes().nest(part.thread).unwrap();
        let Some(row) = nest.rows.get(row + part.skip - 1) else { continue };
        row.bars(trace, &part.time, 500, |bar| {
            names.push(match (bar.thing, trace.span(bar.thing), trace.call(bar.thing)) {
                (Thing::Wait(_), ..) => "wait".into(),
                (_, Some(span), _) if span.name == 0 => format!("{:?}", span.doing),
                (_, Some(span), _) => trace.text(span.name).into(),
                (_, _, call) => trace.text(call.unwrap().name).into(),
            });
        });
    }
    names
}

#[test]
fn a_frame_is_drawn_below_the_command_that_led_to_it() {
    let trace = notes();
    let late = late(&trace);
    let chosen = Chosen::Frame(late);
    let time = chosen.time(&trace);
    assert_eq!((time.end - time.start) / 1_000_000, 31);
    assert_eq!(chosen.sum(&trace).frames, 1);
    assert_eq!(chosen.sum(&trace).missed, 2);
    let [block] = &chosen.flame(&trace, trace.lanes())[..] else { panic!() };
    let root = trace.span(block.root.unwrap()).unwrap();
    assert_eq!(trace.text(root.name), "Library: Sort");
    assert_eq!(block.depth, 4);
    assert_eq!(row(&trace, block, 1), ["read notes.db", "Layout", "Paint", "Draw"]);
    assert_eq!(row(&trace, block, 2)[..2], ["file.read", "file.read"]);
    assert_eq!(row(&trace, block, 3), ["wait", "wait"]);
    let cause = trace.span(trace.cause(late).unwrap()).unwrap();
    assert_eq!(trace.text(cause.name), "read notes.db");
}

#[test]
fn a_frame_that_no_command_led_to_is_its_own_root() {
    let trace = notes();
    let [block] = &Chosen::Frame(3).flame(&trace, trace.lanes())[..] else { panic!() };
    assert_eq!(block.root, Some(Thing::Frame(3)));
    assert_eq!(row(&trace, block, 1), ["Library", "Layout", "Paint", "Draw"]);
    assert_eq!(trace.command_of(Thing::Frame(3)), None);
}

#[test]
fn a_stretch_is_drawn_by_thread() {
    let trace = notes();
    let ms = 1_000_000;
    let chosen = Chosen::Time(2_000 * ms..2_200 * ms);
    let blocks = chosen.flame(&trace, trace.lanes());
    let threads: Vec<u32> = blocks.iter().map(|block| block.parts[0].thread).collect();
    assert_eq!(threads, [0, 1, 2]);
    let sum = chosen.sum(&trace);
    assert_eq!((sum.late, sum.missed), (1, 2));
    // A part of the late frame is a part of what was late.
    let late = trace.time(Thing::Frame(late(&trace)));
    let part = Chosen::Time(late.start + 12 * ms..late.start + 13 * ms);
    assert_eq!(part.sum(&trace), Sum { frames: 1, late: 1, missed: 2 });
    let all = &trace.lanes().all;
    let is_in = |thing: &Thing| {
        let time = trace.time(*thing);
        time.start < late.start + 13 * ms && time.end > late.start + 12 * ms
    };
    let things: Vec<Thing> = part.things(&trace, all).collect();
    assert_eq!(things, all.iter().filter(is_in).collect::<Vec<_>>());
    assert_eq!(things.len(), part.count(&trace, all));
    // Nothing goes on after the end.
    let after = Chosen::Time(7_000 * ms..8_000 * ms);
    assert!(after.flame(&trace, trace.lanes()).is_empty());
    assert_eq!(after.sum(&trace), Sum::default());
}

#[test]
fn a_thing_says_what_it_was() {
    let trace = notes();
    let late = late(&trace);
    let read = trace.detail(trace.cause(late).unwrap());
    assert_eq!((read.took_ns, read.frame, read.thread), (19_200_000, Some(late), Some(0)));
    assert_eq!(read.place, Some(Place { file: "src/library.rs", line: 131 }));
    let [Group { count: 2, amount: 401_408, waits: false, .. }] = read.calls[..] else {
        panic!("{:?}", read.calls)
    };
    assert_eq!((read.failed, read.error), (0, 0));

    // A call is from the line that its stack leads to.
    let network = trace.lanes().lanes.iter().find(|lane| lane.what == What::Network).unwrap();
    let connect = trace.lanes().row(network).unwrap().get(0).unwrap();
    let connect = trace.detail(connect);
    assert_eq!(connect.place, Some(Place { file: "src/sync.rs", line: 51 }));
    assert_eq!((connect.frame, connect.thread), (None, Some(2)));
    assert_eq!(connect.waited_ns, 40_960_000);
}

#[test]
fn the_calls_in_a_thing_are_counted_with_the_first_error() {
    let failed = |start_ns, error| {
        Part::Call(dkv::trace::Call {
            thread: WINDOWS,
            start_ns,
            took_ns: 5,
            to: To::File,
            name: 1,
            error,
            ..Default::default()
        })
    };
    let parts = [
        call(To::File, [1, 0], 10, 5),
        failed(20, 4),
        failed(30, 3),
        call(To::Wait, [2, 0], 40, 50),
        // Outside, before and after.
        call(To::File, [1, 0], 0, 5),
        call(To::File, [1, 0], 100, 5),
        span(Doing::Own, 10, 90),
    ];
    let trace =
        trace(&["directory.open", "process.poll", "Permission denied", "No such file"], &parts);
    let detail = trace.detail(Thing::Span(0));
    assert_eq!((detail.failed, trace.text(detail.error)), (2, "No such file"));
    // What only waits comes last, though it took longest.
    let calls: Vec<(u32, u64)> =
        detail.calls.iter().map(|group| (group.name, group.count)).collect();
    assert_eq!(calls, [(1, 3), (2, 1)]);
}

#[test]
fn what_a_thing_lay_in_is_told_from_outside_in() {
    let parts = [
        call(To::File, [0, 0], 30, 5),
        span(Doing::Own, 20, 40),
        span(Doing::Command, 10, 80),
        span(Doing::Turn, 0, 100),
        span(Doing::Turn, 200, 10),
        Part::Frame(frame(1, 120, 10)),
    ];
    let trace = trace(&[], &parts);
    let around = [Thing::Span(0), Thing::Span(1), Thing::Span(2)];
    assert_eq!(trace.around(Thing::Call(0)), around);
    assert_eq!(trace.around(Thing::Span(1)), around[..1]);
    assert!(trace.around(Thing::Span(3)).is_empty());
    assert_eq!(trace.command_of(Thing::Span(0)), Some(Thing::Span(1)));
    assert_eq!(trace.command_of(Thing::Span(3)), None);
    assert_eq!(trace.command_of(Thing::Frame(0)), Some(Thing::Span(1)));
}
