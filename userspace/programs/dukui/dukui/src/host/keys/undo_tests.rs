// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Undo and redo through the window, as the person drives them (section
//! 9.10): a button's presses are a step each, a switch's quick changes
//! merge, and go when they come back to where they began, a pause or a
//! change of focus ends a run, redo runs the inverses' own inverses, a new
//! step ends the redo history, and a step whose inverse names what is
//! gone is dropped with the person told why.

use std::time::Duration;

use crate::access::{Politeness, Role};
use crate::command::SetsValue;
use crate::element::{Element, IntoElement};
use crate::testing::{Announcement, TestApp};
use crate::{Attributes, CommandState, Commands, Component, Cx, Text, button, col, toggle};

#[derive(Clone, Debug, PartialEq)]
enum Board {
    Add,
    Take,
    SetLit(bool),
    /// Gives the board a rating of stars.
    Rate(u8),
    /// Takes the last pin away, if there is one.
    Pull,
    /// Puts back a pin that `Pull` took, unless the board was cleared.
    Put,
    Clear,
}

impl Commands for Board {
    fn id(&self) -> &'static str {
        match self {
            Board::Add => "board.add",
            Board::Take => "board.take",
            Board::SetLit(_) => "board.set-lit",
            Board::Rate(_) => "board.rate",
            Board::Pull => "board.pull",
            Board::Put => "board.put",
            Board::Clear => "board.clear",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Board::Add => "Add Pin",
            Board::Take => "Take Pin",
            Board::SetLit(_) => "Light",
            Board::Rate(1) => "One Star",
            Board::Rate(_) => "Two Stars",
            Board::Pull => "Pull Pin",
            Board::Put => "Put Pin",
            Board::Clear => "Clear",
        }))
    }

    fn same_but_value(&self, other: &Board) -> bool {
        matches!(
            (self, other),
            (Board::SetLit(_), Board::SetLit(_)) | (Board::Rate(_), Board::Rate(_))
        )
    }
}

impl SetsValue<bool> for Board {
    fn with_value(self, value: bool) -> Board {
        match self {
            Board::SetLit(_) => Board::SetLit(value),
            other => other,
        }
    }
}

/// A count of pins and a light, with a switch for the light.
#[derive(Default)]
struct Pins {
    pins: u32,
    lit: bool,
    stars: u8,
    cleared: bool,
}

impl Component for Pins {
    type Command = Board;

    fn view(&self) -> Element<Board> {
        col![
            button(Board::Add),
            toggle(self.lit, Board::SetLit).switch(),
            button(Board::Pull),
            button(Board::Clear),
            button(Board::Rate(1)),
            button(Board::Rate(2)),
        ]
        .into_element()
    }

    fn run(&mut self, command: Board, cx: &mut Cx<Pins>) {
        match command {
            Board::Add => {
                self.pins += 1;
                cx.undo(Board::Take);
            }
            Board::Take => {
                self.pins = self.pins.saturating_sub(1);
                cx.undo(Board::Add);
            }
            Board::SetLit(lit) => {
                let before = std::mem::replace(&mut self.lit, lit);
                cx.undo(Board::SetLit(before));
            }
            Board::Rate(stars) => {
                let before = std::mem::replace(&mut self.stars, stars);
                cx.undo(Board::Rate(before));
            }
            Board::Pull => {
                self.pins = self.pins.saturating_sub(1);
                cx.undo(Board::Put);
            }
            Board::Put => {
                self.pins += 1;
                cx.undo(Board::Pull);
            }
            Board::Clear => self.cleared = true,
        }
    }

    fn command_state(&self, command: &Board) -> CommandState {
        match command {
            Board::Put if self.cleared => {
                CommandState::gone(Text::verbatim("the board was cleared."))
            }
            _ => CommandState::available(),
        }
    }
}

#[test]
fn each_press_is_a_step_and_redo_runs_what_undo_took_back() {
    let mut app = TestApp::showing(Pins::default());
    app.click(Role::Button, "Add Pin");
    app.click(Role::Button, "Add Pin");
    assert_eq!(app.undo_names(), ["Undo Add Pin", "Undo Add Pin"]);
    app.press("Ctrl+Z");
    assert_eq!(app.undo_names(), ["Undo Add Pin"]);
    assert_eq!(app.redo_names(), ["Redo Add Pin"]);
    app.press("Ctrl+Shift+Z");
    assert_eq!(app.undo_names().len(), 2);
    assert!(app.redo_names().is_empty());
}

#[test]
fn a_new_step_ends_the_redo_history() {
    let mut app = TestApp::showing(Pins::default());
    app.click(Role::Button, "Add Pin");
    app.press("Ctrl+Z");
    assert_eq!(app.redo_names().len(), 1);
    app.click(Role::Button, "Pull Pin");
    assert!(app.redo_names().is_empty());
}

#[test]
fn a_switch_turned_on_and_off_within_a_second_leaves_no_step() {
    let mut app = TestApp::showing(Pins::default());
    app.click(Role::Switch, "Light");
    assert_eq!(app.undo_names(), ["Undo Light"]);
    app.advance(Duration::from_millis(300));
    app.click(Role::Switch, "Light");
    assert!(app.undo_names().is_empty());
}

#[test]
fn buttons_whose_commands_differ_only_in_their_value_are_a_step_each() {
    let mut app = TestApp::showing(Pins::default());
    app.click(Role::Button, "Two Stars");
    app.click(Role::Button, "One Star");
    app.click(Role::Button, "Two Stars");
    assert_eq!(app.undo_names(), ["Undo Two Stars", "Undo One Star", "Undo Two Stars"]);
}

#[test]
fn a_pause_of_a_second_ends_a_run() {
    let mut app = TestApp::showing(Pins::default());
    app.click(Role::Switch, "Light");
    app.advance(Duration::from_millis(1_200));
    app.click(Role::Switch, "Light");
    assert_eq!(app.undo_names(), ["Undo Light", "Undo Light"]);
}

#[test]
fn a_step_whose_inverse_names_what_is_gone_is_dropped_and_said() {
    let mut app = TestApp::showing(Pins::default());
    app.click(Role::Button, "Add Pin");
    app.click(Role::Button, "Pull Pin");
    app.click(Role::Button, "Clear");
    // Clear records nothing; the top step's inverse, Put, is gone.
    app.press("Ctrl+Z");
    assert_eq!(app.undo_names(), ["Undo Add Pin"]);
    let said = app.announcements();
    assert_eq!(
        said.last(),
        Some(&Announcement {
            text: "Pull Pin can no longer be undone: the board was cleared.".to_owned(),
            politeness: Politeness::Polite,
        })
    );
    app.press("Ctrl+Z");
    assert!(app.undo_names().is_empty());
}
