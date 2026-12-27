// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What large code costs: the work of a key, a scroll and a find is counted
//! on every run, and `the_times` measures it, in a release build and when
//! asked:
//!
//! ```text
//! cargo test --release -p dukui --features testing --lib -- --ignored --nocapture the_times
//! ```

use std::cell::Cell;
use std::time::{Duration, Instant};

use super::{Source, find::counts};
use crate::access::Role;
use crate::controls::field::editor::LOOKED_AT;
use crate::controls::field::input::LAID_OUT;
use crate::layout::Vector;
use crate::style::Token;
use crate::testing::TestApp;
use crate::{Decoration, Decorations, Edit, TextDocument};

const LINE: &str = "    let greyhound = kennel.find(\"Duke\")?; // runs fast\n";

/// Code of about `bytes` bytes with `marks` colored words spread over it.
fn marked(bytes: usize, marks: usize) -> TestApp {
    let mut source = Source::new(&LINE.repeat(bytes / LINE.len()));
    let far = source.text.len() / marks;
    let words = (0..marks).map(|at| {
        let start = at * far / LINE.len() * LINE.len() + 8;
        Decoration::new(start..start + 9).color(Token::Accent)
    });
    source.decorations = Some(Decorations::new(&source.text, words));
    let mut app = source.dressed(|_, editor| editor.line_numbers(true)).shown();
    app.resize(900, 700);
    app.settle();
    // The middle, by way of Go to Line.
    app.press("Ctrl+G");
    app.type_text(&(bytes / LINE.len() / 2).to_string());
    app.press("Enter");
    app
}

/// Does `what` and lets the window show it.
fn timed(app: &mut TestApp, what: impl FnOnce(&mut TestApp)) -> Duration {
    let start = Instant::now();
    what(app);
    app.settle();
    start.elapsed()
}

#[test]
fn a_key_and_a_scroll_cost_what_is_in_view() {
    let mut app = marked(20_000_000, 10_000);
    for work in [
        (|app: &mut TestApp| app.type_text("x")) as fn(&mut TestApp),
        |app| app.scroll(Role::TextField, "Source", Vector::new(0.0, 300.0)),
        |app| app.press("Down"),
    ] {
        LOOKED_AT.set(0);
        let before = LAID_OUT.with(Cell::get);
        work(&mut app);
        app.settle();
        let (looked, laid) = (LOOKED_AT.get(), LAID_OUT.with(Cell::get) - before);
        assert!(laid < 150, "{laid} paragraphs were laid out");
        assert!(looked < 400, "{looked} marks were looked at");
    }
}

#[test]
#[ignore = "it measures times, which a release build alone has"]
fn the_times() {
    let say = |what: &str, took: Duration| println!("{what}: {:.1} ms", took.as_secs_f64() * 1e3);
    let mut app = marked(100_000_000, 10_000);
    let keys = (0..50).map(|_| timed(&mut app, |app| app.type_text("x")));
    let mut keys: Vec<Duration> = keys.collect();
    keys.sort();
    say("a key in the middle of 100 MB with 10,000 marks, the usual", keys[25]);
    say("the slowest of 50", keys[49]);
    let by = Vector::new(0.0, 600.0);
    let scroll = |app: &mut TestApp| app.scroll(Role::TextField, "Source", by);
    let mut scrolls: Vec<Duration> = (0..50).map(|_| timed(&mut app, scroll)).collect();
    scrolls.sort();
    say("a scroll by a page there, the usual", scrolls[25]);
    say("the slowest of 50", scrolls[49]);

    // One app runs on a thread at a time.
    drop(app);
    let lines = 100_000_000 / LINE.len();
    let count = |count: usize| {
        let digits = count.to_string();
        let mut said = String::new();
        for (at, digit) in digits.chars().enumerate() {
            if at > 0 && (digits.len() - at).is_multiple_of(3) {
                said.push(',');
            }
            said.push(digit);
        }
        said
    };
    let mut document = TextDocument::from(LINE.repeat(lines).as_str());
    for at in (0..10).rev() {
        let at = at * document.len() / 10 / LINE.len() * LINE.len();
        document.apply(Edit::replace(at..at, "Seldom\n")).expect("a line starts there");
    }
    let mut source = Source::new("");
    source.text = document;
    let mut app = source.shown();
    app.press("Ctrl+F");
    let start = Instant::now();
    app.type_text("Seldom");
    counts(&mut app, "1 of 10");
    say("all of 10 found in 100 MB", start.elapsed());
    app.press("Ctrl+A");
    let start = Instant::now();
    app.type_text("greyhound");
    counts(&mut app, &format!("1 of more than {}", count(1_000_000)));
    say("a million found in 100 MB", start.elapsed());

    drop(app);
    let mut app =
        Source::new(&(LINE.repeat(1000 / LINE.len()) + "Seldom\n").repeat(10_000)).shown();
    app.press("Ctrl+H");
    app.type_text("Seldom");
    counts(&mut app, "1 of 10,000");
    app.click(Role::TextField, "Replace with");
    app.type_text("Often");
    let took = timed(&mut app, |app| app.click(Role::Button, "Replace all 10,000"));
    say("10,000 replaced in 10 MB", took);
    app.press("Escape");
    say("and undone", timed(&mut app, |app| app.press("Ctrl+Z")));

    drop(app);
    let entry = "{\"name\":\"Duke\",\"kind\":\"greyhound\",\"age\":7},";
    let json = format!("[{}]", entry.repeat(5_000_000 / entry.len()));
    let start = Instant::now();
    let mut app = Source::new(&json).shown();
    say("5 MB on one line opened", start.elapsed());
    say("a key there", timed(&mut app, |app| app.type_text("x")));
    let by = Vector::new(5_000.0, 0.0);
    say("a scroll", timed(&mut app, |app| app.scroll(Role::TextField, "Source", by)));
    say("its end", timed(&mut app, |app| app.press("Ctrl+End")));
}
