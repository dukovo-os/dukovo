// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use dkv::trace::{self, Part};

use super::{DEPTH_MOST, Filter, Lanes, Role, Row, What};
use crate::tests::{DRAWING, WINDOWS, call, span, trace};
use crate::{Doing, Thing, To, read, sample};

fn whats(lanes: &Lanes) -> Vec<What> {
    lanes.lanes.iter().map(|lane| lane.what).collect()
}

fn things(lanes: &Lanes, what: What) -> usize {
    let lane = lanes.lanes.iter().find(|lane| lane.what == what);
    lane.and_then(|lane| lanes.row(lane)).map_or(0, Row::len)
}

#[test]
fn the_lanes_of_an_app_are_those_that_have_something() {
    let trace = read(&sample::bytes()[..]).unwrap();
    let lanes = trace.lanes();
    assert_eq!(
        whats(lanes),
        [
            What::Commands,
            What::Frames,
            What::Thread(0),
            What::Thread(1),
            What::Files,
            What::Services,
            What::Network,
            What::Thread(2),
        ]
    );
    let names = |at: usize| -> Vec<&str> {
        lanes.lanes[at].names.iter().map(|&name| trace.text(name)).collect()
    };
    assert_eq!(names(4), ["file.read"]);
    assert_eq!(names(5), ["docd", "notifyd"]);
    assert_eq!(names(6), ["sync.example.org:443"]);
    assert_eq!(things(lanes, What::Commands), 3);
    assert_eq!(things(lanes, What::Files), 4);
    let roles: Vec<Role> = lanes.nests.iter().map(|nest| nest.role).collect();
    assert_eq!(roles, [Role::Windows, Role::Drawing, Role::Other]);
}

#[test]
fn what_lies_in_another_thing_is_one_row_down_and_a_wait_below_its_call() {
    let waited = |start_ns, took_ns, waited_ns, to| {
        Part::Call(trace::Call {
            thread: WINDOWS,
            start_ns,
            took_ns,
            waited_ns,
            to,
            ..Default::default()
        })
    };
    // The command began with its turn: the longer one is the outer.
    let parts = [
        waited(10, 50, 20, To::File),
        waited(60, 40, 40, To::Wait),
        span(Doing::Command, 0, 100),
        span(Doing::Turn, 0, 200),
        span(Doing::View, 100, 50),
    ];
    let trace = trace(&[], &parts);
    let nest = trace.lanes().nest(0).unwrap();
    let rows: Vec<Vec<Thing>> = nest.rows.iter().map(|row| row.iter().collect()).collect();
    assert_eq!(
        rows,
        [
            vec![Thing::Span(0)],
            vec![Thing::Span(1), Thing::Span(2)],
            // What is there to wait has no wait below it.
            vec![Thing::Call(0), Thing::Call(1)],
            vec![Thing::Wait(0)],
        ]
    );
    assert_eq!(trace.time(Thing::Wait(0)), 10..30);
}

#[test]
fn things_deeper_than_the_last_row_share_it() {
    let most = DEPTH_MOST as u64;
    let parts: Vec<Part<'_>> =
        (0..most + 20).map(|at| span(Doing::Own, at, 1000 - 2 * at)).collect();
    let trace = trace(&[], &parts);
    let rows = &trace.lanes().nest(0).unwrap().rows;
    assert_eq!(rows.len(), DEPTH_MOST);
    assert_eq!(rows.iter().map(Row::len).sum::<usize>(), DEPTH_MOST + 20);
}

#[test]
fn a_filter_leaves_what_it_asks_for() {
    let trace = read(&sample::bytes()[..]).unwrap();
    let left = |filter: Filter| trace.lanes().filtered(&trace, &filter);
    let name = |of: &str| {
        let at = trace.calls.iter().find(|call| trace.text(call.name) == of).unwrap();
        at.name
    };

    // In a name or in what it went to, whatever the letters' case.
    let found = left(Filter { search: " NOTES.db ".into(), ..Filter::default() });
    assert_eq!(things(&found, What::Files), 4);
    assert_eq!(things(&found, What::Services), 0);
    // The lanes stay where they are, and frames say where in time.
    assert_eq!(whats(&found), whats(trace.lanes()));
    assert_eq!(things(&found, What::Frames), 373);
    // The span "read notes.db" is found as well.
    assert_eq!(found.all.iter().filter(|thing| matches!(thing, Thing::Span(_))).count(), 1);

    let only = left(Filter { only: name("file.connect_address"), ..Filter::default() });
    assert_eq!(things(&only, What::Network), 1);
    assert_eq!(things(&only, What::Files), 0);
    assert_eq!(things(&only, What::Commands), 3);

    let without = vec![name("file.read"), name("file.receive")];
    let without = left(Filter { without, ..Filter::default() });
    assert_eq!(things(&without, What::Files), 0);
    assert_eq!(things(&without, What::Network), 1);

    let late = left(Filter { late: true, ..Filter::default() });
    assert_eq!(things(&late, What::Frames), 1);
    assert_eq!(things(&late, What::Files), 2);
    assert_eq!(things(&late, What::Commands), 1);
}

#[test]
fn a_thread_that_only_draws_is_not_one_that_builds_windows() {
    let on =
        |thread, doing| Part::Span(trace::Span { thread, doing, took_ns: 5, ..Default::default() });
    // One thread that does both builds windows.
    let parts = [on(DRAWING, Doing::Draw), on(WINDOWS, Doing::Draw), on(WINDOWS, Doing::Layout)];
    let trace = trace(&[], &parts);
    let roles: Vec<(u32, Role)> =
        trace.lanes().nests.iter().map(|nest| (nest.thread, nest.role)).collect();
    assert_eq!(roles, [(0, Role::Windows), (1, Role::Drawing)]);
}

#[test]
fn the_names_of_a_lane_are_the_most_frequent_in_the_order_they_came() {
    let calls = [1, 2, 3, 3, 4, 4, 2, 5].iter().zip(0..);
    let parts: Vec<Part<'_>> =
        calls.map(|(&name, at)| call(To::Service, [0, name], at, 1)).collect();
    let trace = trace(&["a", "b", "c", "d", "e"], &parts);
    let services = &trace.lanes().lanes[0];
    assert_eq!((services.what, services.names.clone()), (What::Services, vec![2, 3, 4]));
}
