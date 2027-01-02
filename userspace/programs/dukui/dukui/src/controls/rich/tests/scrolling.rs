// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of where a text scrolls to when a heading or a place in it is asked
//! for, whose height is only guessed until then.

use std::fmt::Write;

use super::{Help, app, node};
use crate::access::Role;
use crate::testing::TestApp;

/// A text whose parts are guessed far too short and far too tall: letters
/// wider and narrower than the usual, lists, code and tables.
fn uneven(parts: usize) -> String {
    let mut text = String::new();
    for at in 0..parts {
        let _ = write!(text, "## Part {at}\n\n");
        let _ = match at % 5 {
            0 => write!(text, "{}\n\n", "WWWW MMMM ".repeat(at * 13 % 90)),
            1 => write!(text, "{}\n\n", "ill it, till ".repeat(at * 17 % 90)),
            2 => writeln!(text, "{}", "- one\n  - two\n\n".repeat(at % 9)),
            3 => write!(text, "```\n{}```\n\n", "let it = that;\n".repeat(at % 23)),
            _ => write!(text, "| a | b |\n|---|---|\n{}\n", "| 1 | 2 |\n".repeat(at % 17)),
        };
    }
    text
}

/// How far under the top of the text the heading `name` stands, in points.
fn under_top(app: &mut TestApp, name: &str) -> Option<i32> {
    let page = node(app, Role::Document, "Help").at?;
    let id = app.find(Role::Document, "Help").id();
    let tree = app.tree();
    let nodes = tree.node(id)?.children.iter().filter_map(|id| tree.node(*id));
    let heading = nodes.into_iter().find(|node| node.lines.first().is_some_and(|it| it == name))?;
    Some(heading.at?[1] - page[1])
}

#[test]
fn a_heading_far_away_comes_to_the_top_both_ways_at_any_size_of_text() {
    for (language, size) in [("en-US", 100), ("en-US", 200), ("ar", 100), ("ar", 200)] {
        let mut app = app(&uneven(400));
        app.set_languages(&[language], language);
        app.set_text_size(size);
        for part in [250, 3, 377, 120, 121, 119, 0] {
            app.run(Help::Pick(format!("part-{part}")));
            let under = under_top(&mut app, &format!("Part {part}"));
            // What is free above a heading shows with it.
            let free = i32::try_from(22 * size / 100).expect("it is small");
            assert!(under.is_some_and(|it| (0..=free).contains(&it)), "{part}: {under:?}");
        }
    }
}

#[test]
fn picking_the_same_heading_again_goes_back_to_it() {
    let mut app = app(&uneven(400));
    for _ in 0..2 {
        app.run(Help::Go("part-50".into()));
        assert!(under_top(&mut app, "Part 50").is_some_and(|it| it < 30));
        app.press("End");
        assert_eq!(under_top(&mut app, "Part 50"), None);
    }
}

#[test]
fn a_heading_near_the_end_shows_with_the_end_of_the_text() {
    let mut app = app(&uneven(400));
    app.run(Help::Pick("part-399".into()));
    let [_, _, _, tall] = node(&mut app, Role::Document, "Help").at.expect("it shows");
    assert!(under_top(&mut app, "Part 399").is_some_and(|it| (0..tall).contains(&it)));
}
