// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use dkv::trace::{self, Lost, Part, Place};
use serde_json::Value;

use super::write;
use crate::tests::{WINDOWS, frame, trace};
use crate::{Trace, read, sample};

fn written(trace: &Trace) -> Value {
    let mut out = Vec::new();
    write(trace, &mut out).unwrap();
    serde_json::from_slice(&out).unwrap()
}

/// The rules of the "Trace Event Format" for the kinds of events that are
/// written.
fn check(event: &Value) {
    let has = |key: &str| event.get(key).is_some();
    let phase = event["ph"].as_str().unwrap();
    assert!(event["name"].is_string() && event["pid"].is_u64() && event["tid"].is_u64());
    match phase {
        "X" => assert!(event["ts"].is_number() && event["dur"].is_number() && has("cat")),
        "b" | "e" => assert!(event["ts"].is_number() && event["id"].is_string() && has("cat")),
        "i" => assert!(event["ts"].is_number() && event["s"] == "g"),
        "M" => assert!(event["args"].is_object() && !has("ts")),
        other => panic!("{other}"),
    }
}

#[test]
fn a_trace_is_written_as_the_format_has_it() {
    let trace = read(&sample::bytes()[..]).unwrap();
    let written = written(&trace);
    assert_eq!(written["displayTimeUnit"], "ms");
    let events = written["traceEvents"].as_array().unwrap();
    events.iter().for_each(check);
    let count = |phase: &str| events.iter().filter(|event| event["ph"] == phase).count();
    assert_eq!(count("X"), trace.calls.len() + trace.spans.len());
    assert_eq!((count("b"), count("e")), (373, 373));
    let read = events.iter().find(|event| event["name"] == "read notes.db").unwrap();
    assert_eq!((&read["ts"], &read["dur"]), (&2_133_100.0.into(), &19_200.0.into()));
    assert_eq!(read["args"]["from"], "src/library.rs:131");
    let names = |of: &str| -> Vec<&str> {
        let named = events.iter().filter(|event| event["name"] == of);
        named.map(|event| event["args"]["name"].as_str().unwrap()).collect()
    };
    assert_eq!(names("process_name"), ["notes"]);
    assert_eq!(names("thread_name"), ["notes", "render", "sync"]);
}

#[test]
fn what_an_app_named_stays_a_text_and_a_time_keeps_its_nanoseconds() {
    let odd = "a \"quoted\" \\ name\n\u{7}";
    let parts = [
        Part::Stack(vec![4]),
        Part::Place(Place { address: 4, file: 1, line: 7 }),
        Part::Call(trace::Call {
            thread: WINDOWS,
            start_ns: 1_234_567,
            took_ns: 1,
            waited_ns: 1,
            name: 1,
            subject: 1,
            amount: 5,
            error: 1,
            stack: 1,
            ..Default::default()
        }),
        Part::Frame(trace::Frame { shown_ns: 9_000_000, ..frame(3, 5, 5) }),
        Part::Lost { time_ns: 5_000, what: Lost::Calls, count: 9 },
    ];
    let trace = trace(&[odd], &parts);
    let mut out = Vec::new();
    write(&trace, &mut out).unwrap();
    let text = String::from_utf8(out).unwrap();
    assert!(text.contains("\"ts\":1234.567,\"dur\":0.001"), "{text}");
    let events = written(&trace)["traceEvents"].take();
    let events = events.as_array().unwrap();
    events.iter().for_each(check);
    let call = events.iter().find(|event| event["ph"] == "X").unwrap();
    assert_eq!((&call["name"], &call["args"]["error"]), (&odd.into(), &odd.into()));
    assert_eq!(call["args"]["from"], format!("{odd}:7"));
    let lost = events.iter().find(|event| event["ph"] == "i").unwrap();
    assert_eq!((&lost["args"]["at_least"], &lost["name"]), (&9.into(), &"calls lost".into()));
    assert!(events.iter().any(|event| event["name"] == "Late frame"));
}
