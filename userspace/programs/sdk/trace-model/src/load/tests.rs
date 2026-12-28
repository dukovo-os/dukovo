// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use dkv::trace::{self, HEAD, Lost, Part, Place, Writer};

use crate::tests::{WINDOWS, call, trace};
use crate::{Call, Loader, Loss, Thing, To, read, sample};

#[test]
fn a_trace_is_read_whole_however_it_comes_in_pieces() {
    let bytes = sample::bytes();
    let whole = read(&bytes[..]).unwrap();
    assert_eq!((whole.frames.len(), whole.calls.len()), (373, 8214));
    assert_eq!(whole.ended.unwrap().slower_by(), Some(6));
    assert_eq!(whole.about.name, "Notes");
    let mut loader = Loader::default();
    for piece in bytes[HEAD.len()..].chunks(7) {
        loader.push(piece).unwrap();
    }
    let pieced = loader.finish();
    assert_eq!(pieced.calls, whole.calls);
    assert_eq!(pieced.spans, whole.spans);
    assert_eq!(pieced.end_ns, whole.end_ns);
}

#[test]
fn what_is_no_trace_is_refused_and_one_cut_off_is_read_up_to_there() {
    for bytes in [&b""[..], b"dukovo", b"PK\x03\x04 something else altogether", b"dukovo trace 2\n"]
    {
        assert_eq!(read(bytes).unwrap_err().to_string(), "it is not a trace of an app");
    }
    let bytes = sample::bytes();
    let cut = read(&bytes[..bytes.len() / 2]).unwrap();
    assert!(cut.ended.is_none());
    assert!(!cut.calls.is_empty() && cut.calls.len() < 8214);
}

#[test]
fn bytes_that_are_anything_do_no_harm() {
    let bytes = sample::bytes();
    // Every 97th byte another one, from another place each time.
    for from in 0..60 {
        let mut broken = bytes.clone();
        for at in (HEAD.len() + from..broken.len()).step_by(97) {
            broken[at] = broken[at].wrapping_mul(31).wrapping_add(from as u8);
        }
        let mut loader = Loader::default();
        let _ = loader.push(&broken[HEAD.len()..]);
        let trace = loader.finish();
        for (_, frame) in trace.late() {
            assert!(frame.missed > 0);
        }
        let things = trace.lanes().all.iter().take(500).collect::<Vec<Thing>>();
        for thing in things {
            let _ = (trace.detail(thing), trace.advice(thing), trace.around(thing));
        }
        let _ = trace.costliest(10);
        crate::chrome::write(&trace, std::io::sink()).unwrap();
    }
}

#[test]
fn calls_are_in_the_order_of_their_beginning_with_their_data() {
    let data = |byte| Part::Data { input: &[], output: byte };
    let parts = [
        call(To::File, [1, 0], 500, 10),
        data(b"late"),
        call(To::File, [1, 0], 100, 1000),
        data(b"early"),
    ];
    let trace = trace(&["file.read"], &parts);
    assert_eq!(trace.calls[0].start_ns, 100);
    assert_eq!(trace.data(0).unwrap().1, b"early");
    assert_eq!(trace.data(1).unwrap().1, b"late");
    assert_eq!(trace.data(2), None);
}

#[test]
fn a_call_is_from_the_innermost_line_of_the_apps_own_code() {
    let place = |address, file, line| Part::Place(Place { address, file, line });
    let on = |stack| Part::Call(trace::Call { thread: WINDOWS, stack, ..Default::default() });
    // The innermost address is in a library. The one after it is in two
    // functions, one put into the other.
    let parts = [
        Part::Stack(vec![7, 8, 9]),
        Part::Stack(vec![7]),
        place(9, 1, 3),
        place(8, 2, 131),
        place(8, 1, 40),
        on(1),
        on(2),
        on(0),
        on(99),
    ];
    let trace = trace(&["src/main.rs", "src/library.rs"], &parts);
    let from = trace.origin(1).unwrap();
    assert_eq!((from.file, from.line), ("src/library.rs", 131));
    let all: Vec<(&str, u32)> = trace.places(1).map(|place| (place.file, place.line)).collect();
    assert_eq!(all, [("src/library.rs", 131), ("src/main.rs", 40), ("src/main.rs", 3)]);
    assert_eq!([2, 0, 99].map(|stack| trace.origin(stack)), [None; 3]);
    assert_eq!(trace.addresses(), [7, 8, 9]);
}

#[test]
fn what_is_missing_is_counted_by_what_it_is() {
    let lost = |time_ns, what, count| Part::Lost { time_ns, what, count };
    let parts = [
        lost(5, Lost::Calls, 2),
        lost(1, Lost::Marks, 7),
        lost(9, Lost::Calls, u64::MAX),
        call(To::System, [0, 0], 0, 1),
    ];
    let trace = trace(&[], &parts);
    assert_eq!(trace.losses[0], Loss { time_ns: 1, what: Lost::Marks, count: 7 });
    assert_eq!((trace.lost(Lost::Marks), trace.lost(Lost::Calls)), (7, u64::MAX));
    assert_eq!(trace.calls_made(), u64::MAX);
}

#[test]
fn threads_past_the_last_that_is_kept_share_that() {
    let mut writer = Writer::default();
    for thread in 0..crate::THREADS_MOST as u64 + 5 {
        writer.put(&Part::Call(trace::Call { thread, start_ns: thread, ..Default::default() }));
    }
    let mut loader = Loader::default();
    loader.push(&writer.take()).unwrap();
    let trace = loader.finish();
    assert_eq!(trace.threads.len(), crate::THREADS_MOST);
    assert_eq!(trace.calls.last().unwrap().thread as usize, crate::THREADS_MOST - 1);
}

#[test]
fn the_data_of_a_call_that_is_one_too_many_goes_with_it() {
    let mut loader = Loader::default();
    loader.trace.calls = vec![Call::default(); crate::CALLS_MOST - 1];
    let mut writer = Writer::default();
    for output in [b"kept", b"gone"] {
        writer.put(&call(To::File, [1, 0], 500, 10));
        writer.put(&Part::Data { input: &[], output });
    }
    loader.push(&writer.take()).unwrap();
    let data = &loader.trace.data;
    assert_eq!(&*data[&(crate::CALLS_MOST as u32 - 1)].1, b"kept");
    assert_eq!((data.len(), loader.left_out[0]), (1, 1));
}
