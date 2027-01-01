// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A megabyte of JSON is checked in under 100 ms (design section 12), in a
//! release build; a debug build leaves the test out.

#![forbid(unsafe_code)]

use std::time::{Duration, Instant};

use text_checks::{Kind, Schema, check};

/// A megabyte of JSON as programs write it: objects of a few keys each.
fn megabyte() -> String {
    let mut text = String::from("[\n");
    let mut number = 0;
    while text.len() < 1 << 20 {
        text.push_str(&format!(
            "  {{\"id\": {number}, \"name\": \"entry {number}\", \"tags\": [\"a\", \"b\"], \
             \"ratio\": 0.5, \"on\": true, \"note\": null}},\n"
        ));
        number += 1;
    }
    text.push_str("  {}\n]\n");
    text
}

/// The median of nine checks.
fn measured(text: &str, schema: Option<&Schema>) -> Duration {
    let mut times: Vec<Duration> = (0..9)
        .map(|_| {
            let start = Instant::now();
            let findings = check(text, Kind::Json, schema, &|| false);
            assert!(findings.listed.is_empty() && !findings.stopped, "{findings:?}");
            start.elapsed()
        })
        .collect();
    times.sort();
    times[4]
}

#[test]
#[cfg_attr(debug_assertions, ignore = "measured in a release build")]
fn a_megabyte_of_json_is_checked_within_100_ms() {
    let text = megabyte();
    let schema = Schema::from_json(
        "{\"items\": {\"type\": \"object\", \"properties\": {\"id\": {\"type\": \"integer\"}, \
         \"name\": {\"type\": \"string\"}, \"ratio\": {\"maximum\": 1}}}}",
    )
    .expect("a schema");
    let plain = measured(&text, None);
    let with_schema = measured(&text, Some(&schema));
    println!("{} bytes: {plain:?}, with a schema {with_schema:?}", text.len());
    assert!(plain < Duration::from_millis(100), "{plain:?}");
}
