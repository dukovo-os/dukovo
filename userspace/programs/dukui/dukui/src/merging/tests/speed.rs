// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an edit of a long text costs: counted on every run, and measured in a
//! release build and when asked:
//!
//! ```text
//! cargo test --release -p dukui --features testing --lib -- --ignored --nocapture times_of_a_draft
//! ```

use std::time::Instant;

use super::super::{Origin, WORKED};
use super::*;

/// 5,000 lines with 200 places, and as many lines that one side changed.
pub(crate) fn long() -> [String; 3] {
    let line = |at: usize, word: &str| format!("    let {word}_{at} = harbor.find({at}, 20)?;\n");
    let side = |own: &str, alone: usize| {
        (0..5_000)
            .map(|at| match at % 25 {
                3 => line(at, own),
                9 if (at / 25) % 2 == alone => line(at, own),
                _ => line(at, "tide"),
            })
            .collect::<String>()
    };
    [(0..5_000).map(|at| line(at, "tide")).collect(), side("moon", 0), side("ship", 1)]
}

fn long_draft() -> MergeDraft {
    let [base, one, other] = long();
    draft(&base, &one, &other)
}

#[test]
fn an_edit_works_out_its_place_and_nothing_else() {
    let mut draft = long_draft();
    assert_eq!((draft.open(), draft.places().count()), (200, 200));
    let places: Vec<usize> = draft.places().map(|place| place.region).collect();
    WORKED.set(0);
    draft.apply(MergeEdit::answer(places[100], Answer::Both { one_first: true }));
    assert!(WORKED.get() < 200, "{} bytes for an answer", WORKED.get());
    WORKED.set(0);
    let at = draft.bytes(places[120]).start;
    draft.apply(replace(at..at, "x"));
    assert_eq!(WORKED.get(), 0, "a letter");
    // A view asks for its lines after each, and again for the same ones.
    let lines = draft.text_so_far().line_of(at)..;
    for line in lines.clone().take(40) {
        let _ = draft.line(line);
    }
    let first = WORKED.get();
    assert!(first < 5_000, "{first} bytes for the 40 lines in view");
    draft.apply(replace(at..at, "y"));
    for line in lines.take(40) {
        let _ = draft.line(line);
    }
    assert!(WORKED.get() - first < 200, "{} bytes after a letter", WORKED.get() - first);
}

/// One place of 50,000 lines, of which no line is the same on both sides or as
/// before.
#[test]
fn a_letter_in_a_place_of_fifty_thousand_lines_is_not_felt() {
    let side = |word: &str| -> String {
        (0..50_000)
            .map(|at| format!("    let {word}_{at} = harbor.find({at}, 20)?;\n"))
            .collect::<Vec<_>>()
            .concat()
    };
    let mut draft = draft(&side("tide"), &side("moon"), &side("ship"));
    let place = draft.here().unwrap().region;
    assert_eq!((draft.places().count(), draft.regions().len()), (1, 1));
    draft.apply(MergeEdit::answer(place, Answer::One));
    let _ = draft.line(25_000);
    let start = Instant::now();
    for at in 0..5 {
        let at = draft.text_so_far().line_start(25_000 + at);
        draft.apply(replace(at..at, "x"));
        for line in 25_000..25_040 {
            let _ = draft.line(line);
        }
    }
    // A debug build on a computer with other work takes far less than that.
    assert!(start.elapsed().as_secs() < 5, "{:?} for five letters", start.elapsed());
    for line in [0, 24_999, 49_999] {
        assert_eq!(draft.line(line).origin, Some(Origin::One));
    }
}

#[test]
#[ignore = "it measures times, which a release build alone has"]
fn times_of_a_draft() {
    let say = |what: &str, start: Instant, times: usize| {
        println!("{what}: {:.1} us", start.elapsed().as_secs_f64() * 1e6 / times as f64);
    };
    let start = Instant::now();
    let mut draft = long_draft();
    say("a draft of 5,000 lines with 200 places", start, 1);
    let places: Vec<usize> = draft.places().map(|place| place.region).collect();
    let shown = draft.clone();
    let start = Instant::now();
    for place in &places {
        draft.apply(MergeEdit::answer(*place, Answer::Both { one_first: true }));
    }
    say("an answer", start, places.len());
    let start = Instant::now();
    for place in &places {
        let at = draft.bytes(*place).start;
        draft.apply(replace(at..at, "x"));
    }
    say("a letter", start, places.len());
    assert_ne!(shown.text_so_far().revision(), draft.text_so_far().revision());
}
