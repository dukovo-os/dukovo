// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which step the undo bar offers (sections 9.10 and 20.3): it goes when
//! the person undoes or records something else, a command that changed
//! nothing offers none, and its Undo never undoes another step.

use std::cell::RefCell;
use std::time::Duration;

use crate::access::Role;
use crate::layout::Length;
use crate::test_gate::Gate;
use crate::testing::TestApp;
use crate::{Attributes, Commands, Component, Cx, Element, IntoElement, Text, button, col, text};

thread_local! {
    /// The commands that ran, in order.
    static RAN: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
    /// Opens for the shredding to end.
    static GATE: RefCell<Gate> = RefCell::default();
}

fn ran() -> Vec<&'static str> {
    RAN.with_borrow(Clone::clone)
}

#[derive(Clone, Debug, PartialEq)]
enum Step {
    /// Records a step and offers its Undo.
    Trash,
    /// Records a step without an offer.
    Move,
    /// Changes nothing, and offers an Undo anyway.
    Again,
    /// Offers the Undo of what its task's result, `Shredded`, records.
    Shred,
    Shredded,
    /// Tells of the move, for eight seconds, with a button of its own.
    Tell,
    Back,
}

impl Commands for Step {
    fn id(&self) -> &'static str {
        match self {
            Step::Trash => "step.trash",
            Step::Move => "step.move",
            Step::Again => "step.again",
            Step::Shred => "step.shred",
            Step::Shredded => "step.shredded",
            Step::Tell => "step.tell",
            Step::Back => "step.back",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Step::Trash => "Trash",
            Step::Move => "Move",
            Step::Again => "Again",
            Step::Shred => "Shred",
            Step::Shredded => "Shredded",
            Step::Tell => "Tell",
            Step::Back => "Back",
        }))
    }
}

/// A window whose notes are at its foot, or over the foot of its buttons,
/// clear of the line under them.
struct Steps {
    held: bool,
}

impl Component for Steps {
    type Command = Step;

    fn view(&self) -> Element<Step> {
        let steps = [Step::Trash, Step::Move, Step::Again, Step::Shred, Step::Tell].map(button);
        let steps = col(steps).width(Length::Fill).height(Length::Fill);
        let steps = if self.held { steps.holds_notes() } else { steps };
        col![steps, text(Text::verbatim("Four notes"))].spacing(0.0).into_element()
    }

    fn run(&mut self, command: Step, cx: &mut Cx<Steps>) {
        RAN.with_borrow_mut(|ran| ran.push(command.id()));
        match command {
            Step::Trash => {
                cx.undo(Step::Back);
                cx.offer_undo(Text::verbatim("Moved to the trash"));
            }
            Step::Move => cx.undo(Step::Back),
            Step::Again => {
                cx.undo(Step::Again);
                cx.offer_undo(Text::verbatim("Nothing changed"));
            }
            Step::Shred => {
                let gate = GATE.with_borrow(Gate::clone);
                cx.spawn_blocking(move || gate.wait(), |()| Step::Shredded);
                cx.offer_undo(Text::verbatim("Shredded"));
            }
            Step::Shredded => cx.undo(Step::Back),
            Step::Tell => {
                let note = cx.show_note(Text::verbatim("Moved"));
                note.stays(Duration::from_secs(8)).command(Step::Back);
            }
            Step::Back => {}
        }
    }
}

fn showing(held: bool) -> TestApp {
    RAN.with_borrow_mut(Vec::clear);
    GATE.take();
    TestApp::showing(Steps { held })
}

fn app() -> TestApp {
    showing(false)
}

#[test]
fn the_bar_is_over_the_foot_of_the_element_that_holds_the_notes() {
    let mut app = showing(true);
    app.resize(440, 260);
    app.click(Role::Button, "Trash");
    let place = |app: &mut TestApp, role, name: &str| app.find(role, name).place().unwrap();
    let [left, top, width, height] = place(&mut app, Role::Status, "Moved to the trash");
    let under = place(&mut app, Role::Label, "Four notes");
    assert!((2 * left + width - 440).abs() <= 2, "{left} and {width} are in the middle");
    assert!((under[1] - 8 - top - height).abs() <= 1, "{top} and {height} are clear of {under:?}");
}

#[test]
fn a_note_stays_as_long_as_it_says_and_goes_when_it_is_closed() {
    let mut app = showing(true);
    app.click(Role::Button, "Move");
    app.click(Role::Button, "Tell");
    app.advance(Duration::from_secs(7));
    assert!(app.note().is_some());
    app.advance(Duration::from_secs(2));
    assert_eq!(app.note(), None);
    app.click(Role::Button, "Tell");
    app.click(Role::Button, "Dismiss");
    assert_eq!(app.note(), None);
    assert_eq!(ran(), ["step.move", "step.tell", "step.tell"], "nothing is undone");
}

#[test]
fn ctrl_z_takes_the_undo_bar_down() {
    let mut app = app();
    app.click(Role::Button, "Trash");
    assert!(app.note().is_some());
    app.press("Ctrl+z");
    assert_eq!(app.note(), None, "the step the bar offered is undone");
    assert_eq!(ran(), ["step.trash", "step.back"]);
}

#[test]
fn the_undo_bar_has_room_for_a_finger_on_its_close_mark() {
    let mut app = app();
    app.click(Role::Button, "Trash");
    assert!(app.note().is_some());
    app.check_accessibility();
}

#[test]
fn a_step_recorded_after_the_offer_takes_the_bar_down() {
    let mut app = app();
    app.click(Role::Button, "Trash");
    app.click(Role::Button, "Move");
    assert_eq!(app.note(), None);
    assert_eq!(ran(), ["step.trash", "step.move"]);
}

#[test]
fn a_command_that_changed_nothing_offers_no_bar_and_keeps_the_one_shown() {
    let mut app = app();
    app.click(Role::Button, "Move");
    app.click(Role::Button, "Again");
    assert_eq!(app.note(), None, "there is no step of its own to undo");
    app.click(Role::Button, "Trash");
    app.click(Role::Button, "Again");
    let note = app.note().expect("the bar of the trash stays");
    assert_eq!(note.text, "Moved to the trash");
    app.click(Role::Button, "Undo");
    // The Undo undid the trash, not the move before it.
    assert_eq!(ran(), ["step.move", "step.again", "step.trash", "step.again", "step.back"]);
    app.press("Ctrl+z");
    assert_eq!(ran().len(), 6, "the move is still there to undo");
}

#[test]
fn the_undo_of_work_a_task_does_is_offered_once_its_result_records_it() {
    let mut app = app();
    app.click(Role::Button, "Shred");
    assert_eq!(app.note(), None, "nothing can be undone yet");
    GATE.with_borrow(Gate::open);
    app.settle();
    assert_eq!(app.note().expect("the step is there").text, "Shredded");
    app.click(Role::Button, "Undo");
    assert_eq!(ran(), ["step.shred", "step.shredded", "step.back"]);
}
