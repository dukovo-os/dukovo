// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The rows of a list of steps, in such a list: pointer, keys, reader,
//! times, what cannot be undone, and their picture.

use super::golden::sheets;
use super::tests::{Cmd, E};
use crate::access::Role;
use crate::layout::Size;
use crate::testing::TestApp;
use crate::time::{Date, DateTime, HourCycle, Time};
use crate::{
    Attributes, CommandState, Commands, Component, Cx, Element, IntoElement, Keys, Text, button,
    col, list, row, step_row, text,
};

#[derive(Clone, Debug, PartialEq)]
enum Act {
    Undo(u32),
    Redo(u32),
    /// Moves a row, in the direction that it says.
    Move(&'static str),
}

impl Commands for Act {
    fn id(&self) -> &'static str {
        match self {
            Act::Undo(_) => "step.undo",
            Act::Redo(_) => "step.redo",
            Act::Move(_) => "step.move",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Act::Undo(_) => "Undo",
            Act::Redo(_) => "Redo",
            Act::Move(to) => to,
        }))
    }
}

fn at(day: &str, hour: u8) -> DateTime {
    let date: Date = day.parse().expect("a date");
    date.at(Time::new(hour, 30))
}

/// Step 1 can be undone, step 2 cannot, step 3 is undone.
struct History {
    undone: Vec<u32>,
    busy: bool,
}

impl History {
    #[allow(clippy::unused_self, reason = "a list's items come from a method")]
    fn steps(&self) -> Keys<u32> {
        (1..=3).collect()
    }

    #[allow(clippy::trivially_copy_pass_by_ref, reason = "a list gives its rows a reference")]
    fn row(&self, &step: &u32) -> Element<Act> {
        let row = step_row("document-save", Text::from(format!("Step {step}")))
            .detail(Text::verbatim("Two files"))
            .at(at(if step == 3 { "2026-12-31" } else { "2027-01-01" }, 9), at("2027-01-01", 12));
        match step {
            2 => row.kept(Text::verbatim("Others have it")),
            _ if self.undone.contains(&step) => row.undone(Act::Redo(step)),
            _ => row.undo(Act::Undo(step)),
        }
        .into_element()
    }
}

impl Component for History {
    type Command = Act;

    fn view(&self) -> Element<Act> {
        list(History::steps, History::row).accessible_name(Text::verbatim("Steps"))
    }

    fn command_state(&self, command: &Act) -> CommandState {
        match command {
            Act::Undo(_) if self.busy => CommandState::unavailable(Text::verbatim("Working")),
            _ => CommandState::available(),
        }
    }

    fn run(&mut self, command: Act, _cx: &mut Cx<History>) {
        match command {
            Act::Undo(step) => self.undone.push(step),
            Act::Redo(step) => self.undone.retain(|undone| *undone != step),
            Act::Move(_) => {}
        }
    }
}

fn history(undone: Vec<u32>, busy: bool) -> TestApp {
    let mut app = TestApp::showing(History { undone, busy });
    app.resize(560, 240);
    app
}

/// Presses what stands at the end of the row of step `step`.
fn press_end(app: &mut TestApp, step: u32) {
    let name = format!("Step {step}");
    let [x, y, width, height] = app.find(Role::ListItem, &name).place().expect("shows");
    let at = (f64::from(x + width) - 30.0, f64::from(y) + f64::from(height) / 2.0);
    app.press_at(at);
    app.release_at(at);
}

fn said(app: &mut TestApp, step: u32) -> String {
    app.find(Role::ListItem, &format!("Step {step}")).description()
}

#[test]
fn a_steps_button_undoes_it_and_then_does_it_again() {
    let mut app = history(Vec::new(), false);
    press_end(&mut app, 1);
    assert!(said(&mut app, 1).contains("Undone"), "{}", said(&mut app, 1));
    press_end(&mut app, 1);
    assert!(!said(&mut app, 1).contains("Undone"), "{}", said(&mut app, 1));
}

#[test]
fn a_steps_button_is_reached_and_pressed_by_the_keys() {
    let mut app = history(Vec::new(), false);
    for _ in 0..4 {
        app.press("Tab");
        if app.focused().is_some_and(|focused| focused.text() == "Undo") {
            break;
        }
    }
    app.press("Enter");
    assert!(said(&mut app, 1).contains("Undone"), "{}", said(&mut app, 1));
}

#[test]
fn a_steps_button_is_an_action_of_its_row_for_the_reader() {
    let mut app = history(Vec::new(), false);
    app.find(Role::ListItem, "Step 1").perform_named("Undo");
    assert!(said(&mut app, 1).contains("Undone"), "{}", said(&mut app, 1));
    app.find(Role::ListItem, "Step 1").perform_named("Redo");
    assert!(!said(&mut app, 1).contains("Undone"), "{}", said(&mut app, 1));
}

/// A row with two buttons of one command, and where it went last.
struct Moved(&'static str);

impl Component for Moved {
    type Command = Act;

    fn view(&self) -> Element<Act> {
        let row = |moved: &Moved, _: &u32| {
            row![
                text(Text::verbatim("Row")),
                text(Text::verbatim(moved.0)),
                button(Act::Move("Move up")),
                button(Act::Move("Move down")),
            ]
        };
        list(|_: &Moved| Keys::from([1_u32]), row).accessible_name(Text::verbatim("Rows"))
    }

    fn run(&mut self, command: Act, _cx: &mut Cx<Moved>) {
        if let Act::Move(to) = command {
            self.0 = to;
        }
    }
}

#[test]
fn two_buttons_of_one_command_are_two_actions_of_their_row() {
    let mut app = TestApp::showing(Moved("Still"));
    for name in ["Move down", "Move up"] {
        app.find(Role::ListItem, "Row").perform_named(name);
        let said = app.find(Role::ListItem, "Row").description();
        assert!(said.contains(name), "{name}: {said}");
    }
}

/// The row of one step, looked at at noon of the first of January 2027.
struct Single {
    title: &'static str,
    at: DateTime,
}

impl Component for Single {
    type Command = Act;

    fn view(&self) -> Element<Act> {
        step_row("document-save", Text::verbatim(self.title))
            .detail(Text::verbatim("Two files"))
            .at(self.at, at("2027-01-01", 12))
            .undo(Act::Undo(1))
            .into_element()
    }

    fn run(&mut self, _command: Act, _cx: &mut Cx<Single>) {}
}

#[test]
fn a_step_is_told_by_its_day_also_when_the_clock_was_set_back() {
    let midnight = "2027-01-01".parse::<Date>().expect("a date").at(Time::new(0, 0));
    for (at, told) in [
        (midnight, "00:00"),
        // Later than it is.
        (at("2027-01-01", 18), "18:30"),
        (at("2026-12-31", 23), "Yesterday"),
        (at("2027-01-02", 9), "January 2"),
        (at("2026-01-01", 9), "January 1, 2026"),
    ] {
        let mut app = TestApp::showing(Single { title: "Saved", at });
        assert!(app.has(Role::Label, told), "{told}");
    }
    let mut app = TestApp::showing(Single { title: "Saved", at: midnight });
    app.set_hour_cycle(HourCycle::H12);
    assert!(app.has(Role::Label, "12:00\u{202f}AM"), "as the person writes them");
}

/// Where the words `text` stand in the window.
fn words(app: &mut TestApp, text: &str) -> [f64; 4] {
    app.find(Role::Label, text).place().expect("shows").map(f64::from)
}

#[test]
fn a_narrow_row_keeps_its_title_and_has_the_time_under_it() {
    let long = "Discarded all changes in the folder of the program";
    for (width, is_narrow) in [(520, false), (300, true), (220, true)] {
        let mut app = TestApp::showing(Single { title: long, at: at("2026-12-31", 9) });
        app.resize(width, 120);
        let (title, time) = (words(&mut app, long), words(&mut app, "Yesterday"));
        assert!(title[2] >= f64::from(width) * 0.3, "{width}: {title:?}");
        assert_eq!(time[1] >= title[1] + title[3], is_narrow, "{width}: {title:?} {time:?}");
        let button = app.find(Role::Button, "Undo").place().expect("shows").map(f64::from);
        assert!(title[0] + title[2] <= button[0], "{width}: {title:?} {button:?}");
        assert!(button[0] + button[2] <= f64::from(width) + 1.0, "{width}: {button:?}");
    }
}

#[test]
fn the_reader_hears_the_step_when_and_why_it_stays() {
    let mut app = history(vec![3], false);
    let (second, third) = (said(&mut app, 2), said(&mut app, 3));
    assert!(second.contains("Two files") && second.contains("Others have it"), "{second}");
    assert!(third.contains("Yesterday") && third.contains("Undone"), "{third}");
}

#[test]
fn a_step_that_cannot_be_undone_now_takes_no_press() {
    let mut app = history(Vec::new(), true);
    press_end(&mut app, 1);
    assert!(!said(&mut app, 1).contains("Undone"));
}

#[test]
fn step_rows_in_their_variants() {
    let step = |title: &'static str| {
        step_row::<Cmd>("document-save", Text::verbatim(title))
            .detail(Text::verbatim("row.rs, 61 lines"))
    };
    let view: E = col![
        step("Discarded changes").at(at("2027-01-01", 9), at("2027-01-01", 12)).undo(Cmd::Save),
        step("Pushed a branch")
            .at(at("2026-12-31", 9), at("2027-01-01", 12))
            .kept(Text::verbatim("Others have it")),
        step("Pulled").at(at("2026-12-02", 9), at("2027-01-01", 12)).undone(Cmd::Save),
    ];
    sheets("step-row", Size::new(520.0, 180.0), &view);
    sheets("step-row-narrow", Size::new(260.0, 250.0), &view);
}
