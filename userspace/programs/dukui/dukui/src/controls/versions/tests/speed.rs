// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What two long versions cost: the work of a frame is counted on every run,
//! and `the_times` measures it, in a release build and when asked:
//!
//! ```text
//! cargo test --release -p dukui --features testing --lib -- --ignored --nocapture times_of_versions
//! ```

use std::time::Instant;

use super::super::widget::WORK;
use super::*;
use crate::TextDocument;
use crate::collection::heights::TOPS;
use crate::layout::Vector;

/// 100,000 lines, of which every fifth is another in the new version.
fn texts() -> (String, String) {
    let line = |line: usize, word: &str| {
        format!("    let {word}_{line} = kennel.find({line})?; // runs fast\n")
    };
    let old = (0..100_000).map(|at| line(at, "greyhound")).collect();
    let new = (0..100_000).map(|at| line(at, if at % 5 == 2 { "duke" } else { "greyhound" }));
    (old, new.collect())
}

fn compared_long() -> Versions {
    let (old, new) = texts();
    of_texts(&old, &new)
}

#[test]
fn a_scroll_and_a_key_cost_what_is_in_view() {
    let versions = compared_long();
    assert_eq!(versions.changes().len(), 20_000);
    let (mut app, _) = Review::new(&versions).dressed(with_all).shown(900);
    for work in [
        (|app: &mut TestApp| {
            app.scroll(Role::List, "Changes", Vector::new(0.0, 1_000_000.0));
        }) as fn(&mut TestApp),
        |app| app.scroll(Role::List, "Changes", Vector::new(0.0, 300.0)),
        |app| app.press("F7"),
        |app| app.press("PageDown"),
        |app| app.press("Ctrl+End"),
    ] {
        let before = WORK.get();
        TOPS.set(0);
        work(&mut app);
        app.settle();
        let (laid, words) = (WORK.get().0 - before.0, WORK.get().1 - before.1);
        // 400 points hold 20 rows of two lines.
        assert!(laid <= 120, "{laid} lines were laid out");
        assert!(words <= 120, "{words} lines were looked in for words");
        assert!(TOPS.get() < 400, "{} places of rows were found", TOPS.get());
    }
}

#[test]
#[ignore = "it measures times, which a release build alone has"]
fn times_of_versions() {
    let say = |what: &str, start: Instant| {
        println!("{what}: {:.1} ms", start.elapsed().as_secs_f64() * 1e3);
    };
    let (old, new) = texts();
    let (old, new) = (TextDocument::from(old.as_str()), TextDocument::from(new.as_str()));
    for _ in 0..3 {
        let start = Instant::now();
        let versions = Versions::new(&old, &new, &VersionOptions::new());
        say("the versions of 100,000 lines with 20,000 changes", start);
        assert_eq!(versions.changes().len(), 20_000);
    }
    let versions = compared_long();
    let start = Instant::now();
    let (mut app, _) = Review::new(&versions).dressed(with_all).shown(900);
    say("a window with them", start);
    let mut frames: Vec<f64> = (0..50)
        .map(|_| {
            let start = Instant::now();
            app.scroll(Role::List, "Changes", Vector::new(0.0, 300.0));
            app.settle();
            start.elapsed().as_secs_f64() * 1e3
        })
        .collect();
    frames.sort_by(f64::total_cmp);
    println!("a scrolled frame: {:.1} ms the usual, {:.1} ms the slowest", frames[25], frames[49]);
}
