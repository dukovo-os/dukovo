// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use dkv::trace::{self, Part, Place};

use crate::tests::{WINDOWS, trace};
use crate::{To, read, sample};

#[test]
fn calls_of_one_kind_from_one_line_are_one_cost() {
    let made = |start_ns, took_ns, subject, stack, to| {
        Part::Call(trace::Call {
            thread: WINDOWS,
            start_ns,
            took_ns,
            waited_ns: took_ns / 2,
            amount: 10,
            name: 1,
            to,
            subject,
            stack,
            ..Default::default()
        })
    };
    let parts = [
        Part::Stack(vec![100]),
        Part::Stack(vec![200]),
        Part::Place(Place { address: 100, file: 4, line: 1 }),
        Part::Place(Place { address: 200, file: 4, line: 2 }),
        made(0, 40, 2, 1, To::File),
        made(1, 40, 2, 1, To::File),
        // From another line, and to another file.
        made(2, 70, 2, 2, To::File),
        made(3, 90, 3, 1, To::File),
        // One that waits costs nothing.
        made(4, 9_000, 0, 1, To::Wait),
    ];
    let trace = trace(&["file.read", "/a", "/b", "src/main.rs"], &parts);
    let costs = trace.costliest(10);
    let told: Vec<(u32, u32, u64, u64)> = costs
        .iter()
        .map(|cost| (cost.subject, cost.place.unwrap().line, cost.count, cost.took_ns))
        .collect();
    assert_eq!(told, [(3, 1, 1, 90), (2, 1, 2, 80), (2, 2, 1, 70)]);
    assert_eq!((costs[1].amount, costs[1].waited_ns), (20, 40));
    assert_eq!(trace.costliest(1), costs[..1]);
}

#[test]
fn many_short_calls_can_cost_more_than_a_long_one() {
    let trace = read(&sample::bytes()[..]).unwrap();
    let costs = trace.costliest(3);
    let names = costs.iter().map(|cost| trace.text(cost.name)).collect::<Vec<_>>();
    assert_eq!(names, ["file.connect_address", "file.send", "file.read"]);
}
