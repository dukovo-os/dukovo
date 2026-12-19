// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Keys through a pad of buttons, driven as the person drives a window:
//! Tab moves the focus from stop to stop, a shortcut runs the command
//! nearest the focus, the nearest one stops a key when it cannot run, a
//! command with no offer answers its key, `bind` changes an offered
//! command, a sequence waits for its second chord, and `cx.focus` moves
//! the focus.

use std::cell::RefCell;

use crate::command::{Keyed, KeyedMake};
use crate::element::{Element, IntoElement};
use crate::testing::TestApp;
use crate::{Attributes, CommandState, Commands, Component, Cx, Text, button, col};

thread_local! {
    /// The commands the pad ran.
    static RAN: RefCell<Vec<Pad>> = const { RefCell::new(Vec::new()) };
}

fn ran() -> Vec<Pad> {
    RAN.with_borrow_mut(std::mem::take)
}

#[derive(Clone, Debug, PartialEq)]
enum Pad {
    Clear,
    Note(u8),
    Mark,
    Fold,
    Put(u8, u8),
}

impl Commands for Pad {
    fn id(&self) -> &'static str {
        match self {
            Pad::Clear => "pad.clear",
            Pad::Note(_) => "pad.note",
            Pad::Mark => "pad.mark",
            Pad::Fold => "pad.fold",
            Pad::Put(..) => "pad.put",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            Pad::Clear => Attributes::new().shortcuts(&["Ctrl+L"]),
            Pad::Note(_) => Attributes::new().shortcuts(&["Ctrl+N"]),
            Pad::Mark => Attributes::new().shortcuts(&["Ctrl+M"]),
            Pad::Fold => Attributes::new().shortcuts(&["Ctrl+K Ctrl+F"]),
            Pad::Put(..) => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Pad::Clear => "Clear",
            Pad::Note(1) => "Note 1",
            Pad::Note(_) => "Note 2",
            Pad::Mark => "Mark",
            Pad::Fold => "Fold",
            Pad::Put(..) => "Put",
        }))
    }

    fn keyed() -> Vec<Keyed<Pad>> {
        vec![
            Keyed { keys: &["Ctrl+K Ctrl+F"], make: KeyedMake::Whole(Pad::Fold) },
            Keyed {
                keys: &["Ctrl+5"],
                make: KeyedMake::Rebind {
                    id: "pad.put",
                    rebind: |command| match command {
                        Pad::Put(page, _) => Pad::Put(page, 5),
                        other => other,
                    },
                },
            },
        ]
    }
}

/// Three buttons: Clear, which also offers putting on page 1; Note 1;
/// and Mark, which offers Note 2, which never runs.
#[derive(Default)]
struct PadView;

impl Component for PadView {
    type Command = Pad;

    fn view(&self) -> Element<Pad> {
        col![
            button(Pad::Clear).offer(Pad::Put(1, 0)),
            button(Pad::Note(1)),
            button(Pad::Mark).id("mark").offer(Pad::Note(2)),
        ]
        .into_element()
    }

    fn run(&mut self, command: Pad, cx: &mut Cx<PadView>) {
        if command == Pad::Clear {
            cx.focus("mark");
        }
        RAN.with_borrow_mut(|ran| ran.push(command));
    }

    fn command_state(&self, command: &Pad) -> CommandState {
        match command {
            Pad::Note(2) => CommandState::unavailable(Text::verbatim("Page 2 is locked.")),
            _ => CommandState::available(),
        }
    }
}

fn focused(app: &mut TestApp) -> Option<String> {
    app.focused().map(|found| found.text())
}

#[test]
fn tab_moves_the_focus_from_stop_to_stop_and_around() {
    let mut app = TestApp::showing(PadView);
    assert_eq!(focused(&mut app).as_deref(), Some("Clear"));
    app.press("Tab");
    assert_eq!(focused(&mut app).as_deref(), Some("Note 1"));
    app.press("Tab");
    app.press("Tab");
    assert_eq!(focused(&mut app).as_deref(), Some("Clear"));
    app.press("Shift+Tab");
    assert_eq!(focused(&mut app).as_deref(), Some("Mark"));
    assert!(ran().is_empty());
}

#[test]
fn a_shortcut_runs_the_command_nearest_the_focus() {
    let mut app = TestApp::showing(PadView);
    // From Clear, Note 1 comes first in the view.
    app.press("Ctrl+N");
    assert_eq!(ran(), [Pad::Note(1)]);
    app.press("Tab");
    app.press("Ctrl+N");
    assert_eq!(ran(), [Pad::Note(1)]);
}

#[test]
fn the_nearest_command_that_cannot_run_stops_the_key() {
    let mut app = TestApp::showing(PadView);
    app.press("Shift+Tab");
    assert_eq!(focused(&mut app).as_deref(), Some("Mark"));
    // Mark offers Note 2, nearer than Note 1, and Note 2 cannot run.
    app.press("Ctrl+N");
    assert!(ran().is_empty());
}

#[test]
fn a_command_with_no_offer_and_a_bind_answer_their_keys() {
    let mut app = TestApp::showing(PadView);
    app.press("Ctrl+K");
    assert!(ran().is_empty());
    app.press("Ctrl+F");
    assert_eq!(ran(), [Pad::Fold]);
    app.press("Ctrl+5");
    assert_eq!(ran(), [Pad::Put(1, 5)]);
}

#[test]
fn a_sequence_takes_the_key_after_its_first_chord_whatever_it_is() {
    let mut app = TestApp::showing(PadView);
    app.press("Ctrl+K");
    app.press("Ctrl+N");
    assert!(ran().is_empty());
    app.press("Ctrl+N");
    assert_eq!(ran(), [Pad::Note(1)]);
}

#[test]
fn cx_focus_moves_the_focus_to_the_named_element() {
    let mut app = TestApp::showing(PadView);
    app.press("Ctrl+L");
    assert_eq!(ran(), [Pad::Clear]);
    assert_eq!(focused(&mut app).as_deref(), Some("Mark"));
}

#[derive(Clone, Debug, PartialEq)]
enum Pair {
    Begun,
    Single,
}

impl Commands for Pair {
    fn id(&self) -> &'static str {
        match self {
            Pair::Begun => "pair.begun",
            Pair::Single => "pair.single",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            Pair::Begun => Attributes::new().shortcuts(&["Ctrl+J Ctrl+X"]),
            Pair::Single => Attributes::new().shortcuts(&["Ctrl+J"]),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Pair::Begun => "Begun",
            Pair::Single => "Single",
        }))
    }
}

/// A sequence's button, which has the focus, and further on a button
/// whose one chord is the sequence's first.
struct PairView {
    ran: Vec<Pair>,
}

impl Component for PairView {
    type Command = Pair;

    fn view(&self) -> Element<Pair> {
        let ran = format!("Ran: {:?}", self.ran);
        col![button(Pair::Begun), button(Pair::Single), crate::text(ran).heading()].into_element()
    }

    fn run(&mut self, command: Pair, _: &mut Cx<PairView>) {
        self.ran.push(command);
    }
}

#[test]
fn a_nearer_sequence_wins_over_a_farther_single_chord_that_begins_it() {
    let mut app = TestApp::showing(PairView { ran: Vec::new() });
    assert_eq!(focused(&mut app).as_deref(), Some("Begun"));
    app.press("Ctrl+J");
    app.expect(crate::access::Role::Heading, "Ran: []");
    app.press("Ctrl+X");
    app.expect(crate::access::Role::Heading, "Ran: [Begun]");
}
