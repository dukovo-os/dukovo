// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A window read through what assistive services use: what the screen
//! reader was told to say, the order a switch scan visits, what voice
//! control runs for some words, and the rules `check_accessibility` adds
//! for them.

use std::cell::RefCell;

use reading::tree::{Node, Role as Reader, Tree, Update};

use super::{Announcement, GROUPS, ScanStop, scan};
use crate::access::{Politeness, Role};
use crate::dialog::dialog;
use crate::element::{Element, IntoElement};
use crate::testing::TestApp;
use crate::{Attributes, CommandState, Commands, Component, Cx, Text, button, col};

thread_local! {
    /// The commands the window ran.
    static RAN: RefCell<Vec<Note>> = const { RefCell::new(Vec::new()) };
}

fn ran() -> Vec<Note> {
    RAN.with_borrow_mut(std::mem::take)
}

#[derive(Clone, Debug, PartialEq)]
enum Note {
    Save,
    Pin,
    Share,
    Archive,
    Move,
}

impl Commands for Note {
    fn id(&self) -> &'static str {
        match self {
            Note::Save => "note.save",
            Note::Pin => "note.pin",
            Note::Share => "note.share",
            Note::Archive => "note.archive",
            Note::Move => "note.move",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            Note::Save => Attributes::new().shortcuts(&["Ctrl+S"]),
            Note::Share => Attributes::new().shortcuts(&["Ctrl+H"]),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(match self {
            Note::Save => Text::message_in("note-save", "note-save = Save\n"),
            Note::Pin => {
                Text::message_in("note-pin", "note-pin = Pin note\n    .keywords = attach, stick\n")
            }
            Note::Share => {
                Text::message_in("note-share", "note-share = Share\n    .keywords = attach\n")
            }
            Note::Archive => Text::message_in("note-archive", "note-archive = Archive\n"),
            Note::Move => Text::message_in("note-move", "note-move = Move\n"),
        })
    }
}

/// A window of five buttons: Share cannot run, Archive announces what it
/// did, and Move cannot run either.
#[derive(Default)]
struct Notes;

impl Component for Notes {
    type Command = Note;

    fn view(&self) -> Element<Note> {
        col![
            button(Note::Save),
            button(Note::Pin),
            button(Note::Share),
            button(Note::Archive),
            button(Note::Move),
        ]
        .into_element()
    }

    fn run(&mut self, command: Note, cx: &mut Cx<Notes>) {
        if command == Note::Archive {
            cx.announce(Text::data("3 notes archived"));
            cx.announce(Text::data("Undo is on the bar"));
        }
        RAN.with_borrow_mut(|ran| ran.push(command));
    }

    fn command_state(&self, command: &Note) -> CommandState {
        match command {
            Note::Share => CommandState::unavailable(Text::verbatim("Sign in to share.")),
            Note::Move => CommandState::unavailable(Text::verbatim("Nothing to move.")),
            _ => CommandState::available(),
        }
    }
}

fn polite(text: &str) -> Announcement {
    Announcement { text: text.to_owned(), politeness: Politeness::Polite }
}

#[test]
fn a_refused_keys_reason_is_announced_politely() {
    let mut app = TestApp::showing(Notes);
    assert_eq!(app.announcements(), []);
    app.press("Ctrl+H");
    assert!(ran().is_empty());
    assert_eq!(app.announcements(), [polite("Sign in to share.")]);
}

#[test]
fn announce_says_what_is_not_on_screen_in_order() {
    let mut app = TestApp::showing(Notes);
    app.click(Role::Button, "Archive");
    assert_eq!(ran(), [Note::Archive]);
    assert_eq!(app.announcements(), [polite("3 notes archived"), polite("Undo is on the bar")]);
    app.press("Ctrl+H");
    assert_eq!(app.announcements().len(), 3);
    app.press("Ctrl+H");
    let refused = "Sign in to share.";
    assert_eq!(app.heard(), ["3 notes archived", "Undo is on the bar", refused, refused]);
}

/// A window whose dialog has a button that announces what it did.
#[derive(Default)]
struct Asking {
    open: bool,
}

impl Component for Asking {
    type Command = Note;

    fn view(&self) -> Element<Note> {
        let asks = dialog(button(Note::Archive)).button(Note::Save).on_cancel(Note::Pin);
        button(Note::Save).dialog(self.open.then_some(asks)).into_element()
    }

    fn run(&mut self, command: Note, cx: &mut Cx<Asking>) {
        match command {
            Note::Archive => cx.announce(Text::data("3 notes archived")),
            Note::Save => self.open = true,
            _ => self.open = false,
        }
    }
}

#[test]
fn what_is_announced_while_a_dialog_has_the_keyboard_is_heard_there() {
    let mut app = TestApp::showing(Asking::default());
    app.click(Role::Button, "Save");
    app.settle();
    assert_eq!(app.heard(), [] as [&str; 0]);
    app.click(Role::Button, "Archive");
    app.settle();
    assert_eq!(app.heard(), ["3 notes archived"]);
}

fn stop(role: Role, name: &str, group: bool) -> ScanStop {
    ScanStop { role, name: name.to_owned(), group }
}

#[test]
fn a_scan_visits_the_controls_that_can_be_chosen_in_focus_order() {
    let mut app = TestApp::showing(Notes);
    assert_eq!(
        app.scan_order(),
        [
            stop(Role::Button, "Save", false),
            stop(Role::Button, "Pin note", false),
            stop(Role::Button, "Archive", false),
        ],
        "Share and Move cannot run, so the scan skips them"
    );
}

fn node(id: u32, role: Reader, name: &str, children: &[u32]) -> Node {
    let name = name.to_owned();
    Node {
        id,
        role,
        name,
        at: Some([0, 0, 40, 40]),
        children: children.to_vec(),
        ..Node::default()
    }
}

fn tree_of(nodes: Vec<Node>) -> Tree {
    let mut tree = Tree::default();
    tree.apply(Update { root: Some(1), focus: Some(1), nodes, ..Update::default() });
    tree
}

#[test]
fn a_scan_visits_a_group_before_its_controls_and_skips_one_with_none() {
    let tree = tree_of(vec![
        node(1, Reader::Window, "Editor", &[2, 3, 6]),
        node(2, Reader::Toolbar, "Format", &[4, 5]),
        node(3, Reader::Group, "Empty", &[]),
        node(4, Reader::Button, "Bold", &[]),
        node(5, Reader::Button, "Italic", &[]),
        node(6, Reader::Button, "Done", &[]),
    ]);
    let mut stops = Vec::new();
    for child in [2, 3, 6] {
        scan(&tree, child, &[4, 5, 6], &mut stops);
    }
    assert_eq!(
        stops,
        [
            stop(Role::Toolbar, "Format", true),
            stop(Role::Button, "Bold", false),
            stop(Role::Button, "Italic", false),
            stop(Role::Button, "Done", false),
        ]
    );
    assert!(GROUPS.contains(&Reader::Toolbar));
}

#[test]
fn saying_a_label_runs_the_command() {
    let mut app = TestApp::showing(Notes);
    app.say("pin note");
    assert_eq!(ran(), [Note::Pin]);
    app.say("Click Save");
    assert_eq!(ran(), [Note::Save]);
}

#[test]
fn saying_a_keyword_runs_the_command_it_names() {
    let mut app = TestApp::showing(Notes);
    app.say("stick");
    assert_eq!(ran(), [Note::Pin]);
}

#[test]
#[should_panic(expected = "Sign in to share.")]
fn saying_the_name_of_a_command_that_cannot_run_fails_with_its_reason() {
    TestApp::showing(Notes).say("share");
}

#[test]
#[should_panic(expected = "finds nothing named \"print\"")]
fn saying_what_nothing_is_named_fails() {
    TestApp::showing(Notes).say("print");
}

#[test]
#[should_panic(expected = "finds 2 things named \"attach\": note.pin, note.share")]
fn saying_a_keyword_two_commands_share_fails_naming_both() {
    TestApp::showing(Notes).say("attach");
}

#[test]
fn a_window_of_named_reachable_buttons_passes_the_new_rules() {
    TestApp::showing(Notes).check_accessibility();
}

/// One button given a name that leaves out its label, or holds it.
#[derive(Default)]
struct Renamed(&'static str);

impl Component for Renamed {
    type Command = Note;

    fn view(&self) -> Element<Note> {
        button(Note::Save).accessible_name(Text::data(self.0))
    }

    fn run(&mut self, _: Note, _: &mut Cx<Renamed>) {}
}

#[test]
fn a_name_that_holds_the_label_passes() {
    TestApp::showing(Renamed("Save the note")).check_accessibility();
}

#[test]
#[should_panic(expected = "shows \"Save\" but is named \"Store\"")]
fn a_name_that_leaves_out_the_label_fails() {
    TestApp::showing(Renamed("Store")).check_accessibility();
}
