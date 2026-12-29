// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where the columns of a box of lines stand, by sizes alone, and lines that
//! are pressed, walked by keys and read.

use dukui_render::geometry::Size;

use super::columns::{Line, plan};
use super::{box_line, line_box};
use crate::access::Role;
use crate::controls::golden::sheets;
use crate::element::{Element, IntoElement};
use crate::icon::decorative;
use crate::testing::TestApp;
use crate::{Attributes, Commands, Component, Cx, Text, button, col, text};

/// Two lines of an icon, words, two columns and an end: the parts 0 to 4 are
/// the first line's and 5 to 9 the second's.
fn two_lines() -> [Line; 2] {
    [0, 5].map(|first| Line {
        ground: None,
        before: None,
        icon: Some(first),
        words: first + 1,
        beside: vec![first + 2, first + 3],
        end: Some(first + 4),
    })
}

/// The parts' widths, all 16 high.
const WIDTHS: [f64; 10] = [20.0, 100.0, 60.0, 80.0, 50.0, 20.0, 140.0, 90.0, 30.0, 70.0];

/// Where each part's left edge is and its top, in a box `width` wide.
fn placed(width: f64) -> (Vec<(f64, f64)>, f64) {
    let lines = two_lines();
    let lines: Vec<&Line> = lines.iter().collect();
    let plan = plan(&lines, width, &mut |part, room| {
        room.fit(Size::new(WIDTHS[part].min(room.max.width), 16.0))
    });
    let mut places = vec![(0.0, 0.0); WIDTHS.len()];
    for (part, at, _) in plan.parts {
        places[part] = (at.x, at.y);
    }
    (places, plan.height)
}

#[test]
fn the_columns_of_all_lines_begin_under_each_other() {
    for width in [480.0, 520.0, 700.0, 1200.0] {
        let (places, _) = placed(width);
        for part in 0..5 {
            assert_eq!(places[part].0, places[part + 5].0, "part {part} at {width}");
        }
        let (words, first, second, end) = (places[6].0, places[2].0, places[3].0, places[4].0);
        assert!(words + 140.0 + 10.0 <= first, "the longest words fit at {width}");
        assert!(first + 90.0 + 10.0 <= second && second + 80.0 + 10.0 <= end);
        assert_eq!(end + 70.0, width - 11.0, "the widest end reaches the edge at {width}");
    }
}

#[test]
fn columns_stand_no_further_from_each_other_than_their_words_and_a_little() {
    let (places, _) = placed(1200.0);
    assert_eq!(places[3].0 - places[2].0, 90.0 + 36.0 + 10.0);
}

#[test]
fn a_narrow_box_has_its_columns_under_the_words_and_the_ends_at_the_edge() {
    let (places, height) = placed(320.0);
    let (words, first, second) = (places[1], places[2], places[3]);
    assert_eq!(words.0, first.0);
    assert!(first.1 >= words.1 + 16.0);
    assert_eq!(first.1, second.1, "both fit beside each other under the words");
    assert_eq!(places[4].0 + 50.0, 320.0 - 11.0, "an end is flush at the edge by itself");
    assert_eq!(places[9].0 + 70.0, 320.0 - 11.0);
    assert!(height > placed(700.0).1);
}

#[test]
fn an_end_wider_than_half_of_a_narrow_box_goes_under_the_words_too() {
    let (places, _) = placed(130.0);
    assert_eq!(places[9].0, places[6].0);
    assert!(places[9].1 > places[6].1 + 16.0);
}

#[derive(Clone, Debug, PartialEq)]
enum Command {
    Choose(usize),
    Stop(usize),
}

const NAMES: [&str; 2] = ["Terminal", "Editor"];

impl Commands for Command {
    fn id(&self) -> &'static str {
        match self {
            Command::Choose(_) => "lines.choose",
            Command::Stop(_) => "lines.stop",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(match self {
            Command::Choose(at) => Text::data(&format!("What {} may do", NAMES[*at])),
            Command::Stop(at) => Text::data(&format!("Stop {}", NAMES[*at])),
        })
    }
}

#[derive(Default)]
struct Clients {
    chosen: usize,
    stopped: Option<usize>,
}

impl Component for Clients {
    type Command = Command;

    fn view(&self) -> Element<Command> {
        line_box((0..2).map(|at| {
            let state = if self.stopped == Some(at) { "stopped" } else { "works" };
            box_line(text(Text::verbatim(NAMES[at])))
                .beside(text(Text::verbatim(state)).caption())
                .at_end(button(Command::Stop(at)))
                .chosen(self.chosen == at)
                .on_choose(Command::Choose(at))
                .key(NAMES[at])
        }))
        .into_element()
    }

    fn run(&mut self, command: Command, _: &mut Cx<Clients>) {
        match command {
            Command::Choose(at) => self.chosen = at,
            Command::Stop(at) => self.stopped = Some(at),
        }
    }
}

#[test]
fn a_press_on_a_lines_words_chooses_it_and_one_on_its_button_does_not() {
    let mut app = TestApp::showing(Clients::default());
    assert!(app.find(Role::Button, "What Terminal may do").is_selected());
    app.click(Role::Label, "Editor");
    assert!(app.find(Role::Button, "What Editor may do").is_selected());
    assert!(!app.find(Role::Button, "What Terminal may do").is_selected());
    app.click(Role::Button, "Stop Terminal");
    assert!(app.find(Role::Button, "What Editor may do").is_selected());
    app.expect(Role::Label, "stopped");
}

#[test]
fn keys_reach_a_line_and_then_what_is_in_it() {
    let mut app = TestApp::showing(Clients::default());
    let focused = |app: &mut TestApp| app.focused().map_or_else(String::new, |node| node.text());
    assert_eq!(focused(&mut app), "What Terminal may do", "the keyboard begins at the first");
    app.press("Tab");
    assert_eq!(focused(&mut app), "Stop Terminal");
    app.press("Tab");
    app.press("Enter");
    assert!(app.find(Role::Button, "What Editor may do").is_selected());
    app.check_accessibility();
}

#[test]
fn the_arrows_go_from_line_to_line_past_what_is_in_them() {
    let mut app = TestApp::showing(Clients::default());
    let focused = |app: &mut TestApp| app.focused().map_or_else(String::new, |node| node.text());
    app.press("Down");
    assert_eq!(focused(&mut app), "What Editor may do");
    app.press("Down");
    assert_eq!(focused(&mut app), "What Editor may do", "there is none below the last");
    app.press("Up");
    assert_eq!(focused(&mut app), "What Terminal may do");
    assert!(app.find(Role::Button, "What Terminal may do").is_selected(), "Enter chooses");
}

#[test]
fn a_box_of_lines_in_its_variants() {
    let words = Text::verbatim;
    let line = |at: usize, icon: &str| {
        let words = col![text(words(NAMES[at])), text(words("works now")).caption()];
        box_line(words)
            .icon(decorative(icon))
            .beside(text(Text::verbatim(["31 actions", "Dec 19"][at])).caption())
            .at_end(button(Command::Stop(at)))
            .on_choose(Command::Choose(at))
    };
    let two = line_box([line(0, "folder").chosen(true), line(1, "edit-copy")]);
    let short = [("9:32 PM", "Text size"), ("Yesterday", "Taskbar")];
    let short =
        short.map(|(when, what)| box_line(text(words(what))).before(text(words(when)).caption()));
    let view: Element<Command> = col![two, line_box(short)].padding(8.0).spacing(8.0);
    sheets("line_box", Size::new(340.0, 260.0), &view);
}
