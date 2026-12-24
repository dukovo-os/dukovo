// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use dkv::trace::Part;

use super::{BARS_EACH, Bar, Row};
use crate::tests::{call, trace};
use crate::{Thing, Time, To, Trace, read, sample};

/// Things of many lengths, close together and far apart, some over others.
fn things(count: u64) -> Trace {
    let mut state = 7u64;
    let mut next = |most: u64| {
        state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963);
        (state >> 33) % most
    };
    let mut start = 0;
    let parts: Vec<Part<'_>> = (0..count)
        .map(|at| {
            start += if at % 50 == 0 { next(100_000) } else { next(40) };
            let took = if at % 90 == 0 { next(50_000) } else { next(60) };
            call(To::File, [0, 0], start, took)
        })
        .collect();
    trace(&[], &parts)
}

fn bars(row: &Row, trace: &Trace, time: &Time, columns: u32) -> Vec<Bar> {
    let mut bars = Vec::new();
    row.bars(trace, time, columns, |bar| bars.push(bar));
    bars
}

#[test]
fn the_bars_of_any_stretch_stand_for_all_that_is_in_it() {
    let trace = things(5000);
    let row = &trace.lanes().all;
    let end = trace.end_ns;
    for (time, columns) in [
        (0..end, 100),
        (0..end, 1),
        (end / 3..end / 2, 640),
        (end / 3..end / 3 + 5000, 300),
        (end / 7..end / 7 + 1, 50),
        (end - 10..end * 2, 77),
    ] {
        let length = (time.end - time.start) as f64;
        let given = bars(row, &trace, &time, columns);
        assert!(given.len() <= columns as usize * BARS_EACH);
        assert!(given.iter().all(|bar| {
            bar.start <= bar.end && bar.start >= 0.0 && bar.end <= f64::from(columns)
        }));
        let is_in = |thing: &Thing| {
            let at = trace.time(*thing);
            at.start < time.end && (at.end > time.start || at.start >= time.start)
        };
        let all: Vec<Thing> = row.iter().filter(is_in).collect();
        if given.len() < columns as usize * BARS_EACH {
            assert_eq!(given.iter().map(|bar| bar.count).sum::<usize>(), all.len(), "{time:?}");
        }
        // What is wider than two columns has a bar of its own.
        let wide = |thing: &&Thing| {
            let at = trace.time(**thing);
            (at.end - at.start) as f64 * f64::from(columns) / length >= 2.0
        };
        for thing in all.iter().filter(wide) {
            assert!(given.iter().any(|bar| bar.thing == *thing), "{thing:?} in {time:?}");
        }
    }
    assert!(bars(row, &trace, &(5..5), 100).is_empty());
    assert!(bars(row, &trace, &(0..end), 0).is_empty());
}

#[test]
fn a_picture_of_a_million_calls_has_no_more_bars_than_room() {
    let trace = read(&sample::long(1_000_000)[..]).unwrap();
    assert!(trace.calls.len() >= 1_000_000);
    let began = std::time::Instant::now();
    let mut pictures = 0;
    let mut length = trace.end_ns;
    while length > 1000 {
        let start = (trace.end_ns - length) / 2;
        for lane in &trace.lanes().lanes {
            let row = trace.lanes().row(lane).unwrap();
            assert!(bars(row, &trace, &(start..start + length), 1200).len() <= 4800);
        }
        pictures += 1;
        length /= 3;
    }
    // Far more than it takes: this is a build without optimization on a
    // machine that does other things too. Going through a million calls for
    // each lane and picture takes many times as long.
    let each = began.elapsed() / pictures;
    assert!(each.as_millis() < 150, "{each:?} for a picture");
}

#[test]
fn the_thing_on_top_is_the_one_that_began_last() {
    let parts =
        [(0, 1000), (100, 50), (200, 50)].map(|(at, took)| call(To::File, [0, 0], at, took));
    let trace = trace(&[], &parts);
    let row = &trace.lanes().all;
    assert_eq!(row.top(&trace, &(120..121)), Some(Thing::Call(1)));
    assert_eq!(row.top(&trace, &(170..171)), Some(Thing::Call(0)));
    assert_eq!(row.top(&trace, &(240..900)), Some(Thing::Call(2)));
    assert_eq!(row.top(&trace, &(1000..1001)), None);
    assert_eq!(row.position(&trace, Thing::Call(2)), Some(2));
    assert_eq!(row.position(&trace, Thing::Span(2)), None);
}
