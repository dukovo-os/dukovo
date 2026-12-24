// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What shows of a trace, and where the arrow keys go in it.

use trace_model::sample;

use super::*;

const MS: u64 = 1_000_000;

fn read(bytes: &[u8]) -> Look {
    Look::new(Arc::new(trace_model::read(bytes).expect("it is a trace")))
}

fn notes() -> Look {
    read(&sample::bytes())
}

/// What `thing` is called.
fn name(look: &Look, thing: Option<Thing>) -> String {
    let trace = look.trace();
    match thing {
        None => String::new(),
        Some(Thing::Frame(_)) => "frame".into(),
        Some(Thing::Wait(_)) => "wait".into(),
        Some(thing) => match (trace.call(thing), trace.span(thing)) {
            (Some(call), _) => trace.text(call.name).into(),
            (_, Some(span)) if span.name != 0 => trace.text(span.name).into(),
            (_, Some(span)) => format!("{:?}", span.doing),
            _ => unreachable!("a thing is a call, a span, a frame or a wait"),
        },
    }
}

#[test]
fn a_trace_begins_at_its_first_late_frame_on_a_round_time() {
    let look = notes();
    assert_eq!(*look.time(), 2_000 * MS..2_300 * MS);
    assert!(matches!(look.chosen(), Some(Chosen::Frame(_))));
    assert_eq!(name(&look, look.at()), "frame");
    assert_eq!(name(&look, look.thing()), "read notes.db");
}

#[test]
fn a_trace_with_no_late_frame_begins_with_all_of_it() {
    let look = read(&sample::data());
    assert!(look.shows_all());
    assert_eq!(look.thing(), None);
    let nothing = read(&sample::nothing());
    assert!(nothing.shows_all());
}

#[test]
fn the_wheel_leaves_what_is_under_the_pointer_where_it_is() {
    let mut look = notes();
    look.zoom(0.5, 0.25);
    assert_eq!(*look.time(), 2_037_500_000..2_187_500_000);
    look.zoom(2.0, 0.25);
    assert_eq!(*look.time(), 2_000 * MS..2_300 * MS);
}

#[test]
fn what_shows_stays_in_the_trace_and_is_never_shorter_than_a_call() {
    let mut look = notes();
    let whole = look.trace().whole();
    look.zoom(1e9, 0.9);
    assert_eq!(*look.time(), whole);
    look.pan(3.0);
    assert_eq!(*look.time(), whole);
    look.zoom(0.0, 1.0);
    assert_eq!(*look.time(), whole.end - LEAST_NS..whole.end);
    assert!(look.is_near());
    look.pan(5.0);
    assert_eq!(look.time().end, whole.end);
    look.pan(-1e12);
    assert_eq!(*look.time(), 0..LEAST_NS);
    look.zoom(f64::NAN, f64::NAN);
    look.show(u64::MAX - 1..u64::MAX);
    assert_eq!(look.time().end, whole.end);
}

#[test]
fn closing_in_leaves_a_little_beside_the_thing() {
    let mut look = notes();
    let time = look.time_of_it().expect("something is chosen");
    look.close_in_on_it();
    let beside = (time.end - time.start) / 10;
    assert_eq!(*look.time(), time.start - beside..time.end + beside);
}

#[test]
fn the_chosen_frame_stays_while_what_is_picked_lies_in_it() {
    let mut look = notes();
    let frame = look.chosen().cloned();
    let files = |look: &Look, at: usize| look.rows().of_lane(What::Files).unwrap().get(at);
    // The first read is of another command, the next two are of this frame.
    let second = files(&look, 1);
    look.pick(second, Some(What::Files));
    assert_eq!(look.chosen(), frame.as_ref());
    let first = files(&look, 0);
    look.pick(first, Some(What::Files));
    assert_ne!(look.chosen(), frame.as_ref());
    look.pick(None, Some(What::Files));
    assert_eq!((look.chosen(), look.thing()), (None, None));
}

#[test]
fn the_arrows_go_through_a_lane_in_time_and_show_what_they_come_to() {
    let mut look = notes();
    look.enter(What::Files);
    let starts = |look: &mut Look, step| {
        let thing = look.step(step)?;
        let time = look.trace().time(thing);
        assert!(time.start < look.time().end && time.end > look.time().start, "it shows");
        Some(time.start)
    };
    let mut times = vec![starts(&mut look, Step::First).expect("there is one")];
    while let Some(next) = starts(&mut look, Step::Next) {
        times.push(next);
    }
    assert_eq!(times.len(), 4);
    assert!(times.is_sorted());
    assert_eq!(starts(&mut look, Step::Back), Some(times[2]));
    assert_eq!(starts(&mut look, Step::Last), Some(times[3]));
    // From a lane with nothing picked they begin at what shows.
    look.show(2_140 * MS..2_200 * MS);
    look.enter(What::Files);
    assert_eq!(starts(&mut look, Step::Next), Some(times[2]));
    look.enter(What::Files);
    assert_eq!(starts(&mut look, Step::Back), Some(times[2]));
}

#[test]
fn the_arrows_reach_every_thing_of_the_flame_graph() {
    let mut look = notes();
    let mut go = |step| {
        let thing = look.step_below(step);
        name(&look, thing)
    };
    assert_eq!(go(Step::Out), "Library: Sort");
    assert_eq!(go(Step::Out), "", "nothing is above the first");
    assert_eq!(go(Step::Next), "", "nor beside it");
    assert_eq!(go(Step::In), "read notes.db");
    assert_eq!(go(Step::In), "file.read");
    assert_eq!(go(Step::Next), "file.read");
    assert_eq!(go(Step::Next), "file.send", "as deep in the next part of the frame");
    assert_eq!(go(Step::Back), "file.read");
    assert_eq!(go(Step::In), "wait");
    assert_eq!(go(Step::Back), "wait");
    assert_eq!(go(Step::In), "", "nothing is below the last");
    assert_eq!(go(Step::Out), "file.read");
    assert_eq!(go(Step::Out), "read notes.db");
    // From one part of the frame into the next: another thread draws it.
    assert_eq!(go(Step::Next), "Layout");
    assert_eq!(go(Step::Next), "Paint");
    assert_eq!(go(Step::Next), "Draw");
    assert_eq!(go(Step::First), "read notes.db");
    assert_eq!(go(Step::Last), "Draw");
}

#[test]
fn from_thread_to_thread_the_arrows_go_up_and_down() {
    let mut look = notes();
    look.pick(None, None);
    let threads = |look: &mut Look, step| {
        let mut threads = Vec::new();
        while let Some(thing) = look.step_below(step) {
            threads.push(look.trace().thread_of(thing));
            assert!(threads.len() < 100, "it ends");
        }
        threads.dedup();
        threads
    };
    let down = threads(&mut look, Step::In);
    assert_eq!(down.len(), 3);
    let mut up = threads(&mut look, Step::Out);
    up.reverse();
    assert_eq!(up, down);
}

#[test]
fn rows_of_a_filter_that_is_no_longer_asked_for_are_not_taken() {
    let mut look = notes();
    let late = Filter { late: true, ..Filter::default() };
    let sieved = look.rows().filtered(&late);
    assert!(look.sieve(late.clone()));
    assert!(!look.sieve(late.clone()));
    look.sieve(Filter::default());
    let before = look.rows().clone();
    look.sieved(&late, sieved);
    assert!(look.rows().is_same(&before));
}
