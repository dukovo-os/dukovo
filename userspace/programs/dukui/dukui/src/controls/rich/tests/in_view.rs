// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is in view, how it scrolls, and what the reader is told of it.

use std::fmt::Write;
use std::time::Instant;

use super::{Help, app, lines, node, ran};
use crate::Pictures;
use crate::access::Role;
use crate::layout::Vector;
use crate::rich::{Find, RichText};
use crate::testing::TestApp;

/// A text of many paragraphs of different lengths, with a heading before
/// each tenth.
pub(super) fn long(paragraphs: usize) -> String {
    let mut text = String::new();
    for at in 0..paragraphs {
        if at % 10 == 0 {
            let _ = write!(text, "## Part {}\n\n", at / 10);
        }
        let _ = write!(text, "Paragraph {at}{}\n\n", " and more".repeat(at * 7 % 60));
    }
    text
}

fn wheel(app: &mut TestApp, by: f64) {
    app.scroll(Role::Document, "Help", Vector::new(0.0, by));
}

/// Where the paragraph of the number `at` is, from the top of the screen.
pub(super) fn top(app: &mut TestApp, at: usize) -> Option<i32> {
    let id = app.find(Role::Document, "Help").id();
    let tree = app.tree();
    let words = format!("Paragraph {at}");
    let is_it = |line: &String| line.split(" and").next() == Some(&words);
    let children = tree.node(id).expect("the text").children.iter();
    let nodes = children.filter_map(|id| tree.node(*id));
    nodes.into_iter().find(|node| node.lines.first().is_some_and(is_it))?.at.map(|at| at[1])
}

#[test]
fn only_what_is_in_view_is_laid_out() {
    let mut app = app(&long(5_000));
    let shown = node(&mut app, Role::Document, "Help").children.len();
    assert!((3..100).contains(&shown), "{shown} blocks");
}

#[test]
fn what_is_read_moves_by_just_what_the_wheel_turns_over_pieces_not_seen_before() {
    let mut app = app(&long(5_000));
    app.run(Help::Pick("part-300".into()));
    let mut at = 3_001;
    let mut last = top(&mut app, at).expect("the paragraph is under its heading");
    for _ in 0..60 {
        wheel(&mut app, -60.0);
        if let Some(now) = top(&mut app, at) {
            assert!((now - last - 60).abs() <= 1, "from {last} to {now}");
        }
        // The next to watch is one that has just come in from above.
        at = (0..=at).rev().take_while(|at| top(&mut app, *at).is_some()).last().unwrap_or(at);
        last = top(&mut app, at).expect("it is in view");
    }
    assert!(at < 2_990, "it went up over {at}");
}

#[test]
fn the_keys_scroll_by_lines_by_pages_and_to_the_ends() {
    let mut app = app(&long(300));
    app.press("End");
    assert!(lines(&mut app).last().is_some_and(|line| line.contains("more")));
    assert!(top(&mut app, 299).is_some());
    app.press("Home");
    let before = top(&mut app, 1).expect("the text's start is in view");
    app.press("Down");
    assert_eq!(top(&mut app, 1), Some(before - 42));
    app.press("PageDown");
    assert_ne!(lines(&mut app)[0], "Part 0");
}

#[test]
fn picking_a_heading_brings_it_to_the_top_and_reading_tells_the_app_where() {
    let mut app = app(&long(300));
    app.run(Help::Pick("part-20".into()));
    assert_eq!(lines(&mut app)[0], "Part 20");
    app.advance(std::time::Duration::from_secs(1));
    assert_eq!(ran().last(), Some(&Help::Read("part-20".into())));
}

#[test]
fn a_heading_that_the_text_jumps_to_is_told_at_once_also_near_the_end() {
    let mut app = app(&long(293));
    app.settle();
    ran();
    app.run(Help::Pick("part-29".into()));
    assert_ne!(lines(&mut app)[0], "Part 29", "others stand above it");
    assert_eq!(ran(), [Help::Read("part-29".into())]);
    app.advance(std::time::Duration::from_secs(1));
    assert_eq!(ran(), [], "the person is still there");
    app.press("Home");
    app.advance(std::time::Duration::from_secs(1));
    assert_eq!(ran().last(), Some(&Help::Read("part-0".into())));
}

#[test]
fn the_place_found_comes_into_sight() {
    let mut app = app(&long(300));
    app.run(Help::Look("paragraph 25".into()));
    assert!(top(&mut app, 25).is_some());
    app.run(Help::Next);
    assert!(top(&mut app, 250).is_some());
}

#[test]
fn the_reader_hears_headings_items_notes_code_tables_and_links() {
    let mut app = app(
        "## Print\n\n3. Load\n4. Send\n\n> [!TIP]\n> See [Ink](help:ink).\n\n```sh\nlp\n```\n\n\
         | a | b |\n|---|---|\n| 1 | 2 |",
    );
    let id = app.find(Role::Document, "Help").id();
    let tree = app.tree();
    let nodes: Vec<_> = tree.node(id).expect("the text").children.iter().collect();
    let nodes: Vec<_> = nodes.into_iter().filter_map(|id| tree.node(*id)).collect();
    assert_eq!((nodes[0].level, &nodes[0].lines[..]), (Some(2), &["Print".to_owned()][..]));
    assert_eq!(nodes[1].set, Some([1, 2]));
    assert_eq!(nodes[3].name, "Tip");
    assert!(nodes[4].name.contains("sh"), "{:?}", nodes[4].name);
    assert_eq!(nodes[5].children.len(), 2);
    let link = node(&mut app, Role::Link, "Ink");
    assert_eq!(link.description, "help:ink");
}

/// The address that the pictures in `pictures` have for `address`.
fn found(pictures: &Pictures, address: &str) -> bool {
    pictures.find(address).is_some()
}

#[test]
fn a_text_names_no_picture_outside_of_what_the_app_gives() {
    let given = Pictures::in_folder("/home/ada/notes");
    for address in ["img/a.png", "./a.png", "././img/./a.png", "a%20b.png"] {
        assert!(found(&given, address), "{address:?}");
    }
    let outside =
        ["../secret.png", "/etc/shadow", "img/../../a.png", "https://a.example/a.png", "a\0b"];
    for address in outside.into_iter().chain(["", ".", "./../a.png", ".//etc/shadow", "%2e%2e/a"]) {
        assert!(!found(&given, address), "{address:?}");
        assert!(!found(&Pictures::in_assets("help"), address), "{address:?}");
    }
}

#[test]
fn a_picture_that_is_not_shown_stands_there_by_its_description() {
    let mut app = app("![The print window](https://a.example/print.png)\n\nMore");
    let picture = node(&mut app, Role::Image, "The print window");
    assert!(picture.at.is_some_and(|[_, _, wide, tall]| wide > 0 && tall > 20));
}

#[test]
#[ignore = "times a release build: cargo test --release -- --ignored"]
fn a_text_of_ten_megabytes_has_its_first_screen_soon() {
    const LONG: usize = 10_000_000;
    let mut times = Vec::new();
    // What a window costs by itself, and what is read once a process.
    lines(&mut app("Words"));
    let code = format!("```\n{}```\n", "let a = b + c;\n".repeat(LONG / 15 + 1));
    let items = "- one of many\n".repeat(LONG / 14 + 1);
    let rows = format!("| a | b |\n|---|---|\n{}", "| one | two |\n".repeat(LONG / 14 + 1));
    for (what, markdown) in
        [("paragraphs", long(42_000)), ("code", code), ("items", items), ("rows", rows)]
    {
        assert!(markdown.len() >= LONG, "{} bytes", markdown.len());
        let start = Instant::now();
        let text = RichText::from_markdown(&markdown);
        let read = start.elapsed();
        let start = Instant::now();
        let mut app = TestApp::showing(super::Page {
            text,
            picked: None,
            find: Find::default(),
            words: String::new(),
        });
        lines(&mut app);
        let shown = start.elapsed();
        println!("{what}: read in {read:?}, shown in {shown:?}");
        times.push((what, shown));
    }
    assert!(times.iter().all(|(_, shown)| shown.as_millis() < 300), "{times:?}");
}
