// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A test app's keyboard and feedback: a sequence written with a space,
//! typed text, the layouts of ADR 1033 reaching Ctrl+Z, the focus order
//! of a right-to-left window, and the sounds and haptics a command asks
//! for.

use std::cell::RefCell;

use super::{Direction, KeyboardLayout, TestApp};
use crate::access::Role;
use crate::command::{Keyed, KeyedMake};
use crate::element::{Element, IntoElement};
use crate::feedback::{Haptic, Sound};
use crate::{Attributes, Commands, Component, Cx, Text, button, button_row, col};

thread_local! {
    /// The commands the window ran.
    static RAN: RefCell<Vec<Tape>> = const { RefCell::new(Vec::new()) };
}

fn ran() -> Vec<Tape> {
    RAN.with_borrow_mut(std::mem::take)
}

#[derive(Clone, Debug, PartialEq)]
enum Tape {
    Add,
    Cut,
    Chime,
    Tap,
    Both,
    Comment,
}

impl Commands for Tape {
    fn id(&self) -> &'static str {
        match self {
            Tape::Add => "tape.add",
            Tape::Cut => "tape.cut",
            Tape::Chime => "tape.chime",
            Tape::Tap => "tape.tap",
            Tape::Both => "tape.both",
            Tape::Comment => "tape.comment",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            Tape::Comment => Attributes::new().shortcuts(&["Ctrl+K Ctrl+C"]),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Tape::Add => "Add",
            Tape::Cut => "Cut",
            Tape::Chime => "Chime",
            Tape::Tap => "Tap",
            Tape::Both => "Both",
            Tape::Comment => "Comment",
        }))
    }

    fn keyed() -> Vec<Keyed<Tape>> {
        vec![Keyed { keys: &["Ctrl+K Ctrl+C"], make: KeyedMake::Whole(Tape::Comment) }]
    }
}

/// Buttons whose commands add a step to undo, play sounds and give taps.
#[derive(Default)]
struct Reel;

impl Component for Reel {
    type Command = Tape;

    fn view(&self) -> Element<Tape> {
        col![
            button_row![button(Tape::Add), button(Tape::Cut), button(Tape::Chime)],
            button_row![button(Tape::Tap), button(Tape::Both)],
        ]
        .into_element()
    }

    fn run(&mut self, command: Tape, cx: &mut Cx<Reel>) {
        match command {
            Tape::Add => cx.undo(Tape::Cut),
            Tape::Cut => cx.undo(Tape::Add),
            Tape::Chime => cx.play_sound(Sound::Done),
            Tape::Tap => cx.haptic(Haptic::Alignment),
            Tape::Both => {
                cx.play_sound(Sound::asset("click"));
                cx.haptic(Haptic::LevelChange);
                cx.play_sound(Sound::Error);
            }
            Tape::Comment => {}
        }
        RAN.with_borrow_mut(|ran| ran.push(command));
    }
}

/// The middle of the focused element on screen, in points.
fn focus_at(app: &mut TestApp) -> (i32, String) {
    let found = app.focused().expect("a stop has the focus");
    let (id, name) = (found.id(), found.text());
    let [x, _, width, _] = app.tree().node(id).and_then(|node| node.at).expect("a place");
    (x + width / 2, name)
}

#[test]
fn a_sequence_written_with_a_space_is_two_chords_one_after_the_other() {
    let mut app = TestApp::showing(Reel);
    app.press("Ctrl+K Ctrl+C");
    assert_eq!(ran(), [Tape::Comment]);
    app.press("Ctrl+K");
    assert!(ran().is_empty());
    app.press("Ctrl+C");
    assert_eq!(ran(), [Tape::Comment]);
}

#[test]
fn spaces_around_a_plus_do_not_split_a_chord() {
    let mut app = TestApp::showing(Reel);
    app.press("Ctrl + K Ctrl + C");
    assert_eq!(ran(), [Tape::Comment]);
}

#[test]
fn a_key_with_no_name_is_refused_with_the_one_that_failed() {
    let mut app = TestApp::showing(Reel);
    let refused = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        app.press("Ctrl+K Hyper+C");
    }))
    .expect_err("a chord that names no key panics");
    let message = refused.downcast_ref::<String>().cloned().unwrap_or_default();
    assert!(message.contains("\"Hyper+C\" names no key"), "{message}");
}

#[test]
fn typed_text_goes_to_the_window_one_character_at_a_time() {
    let mut app = TestApp::showing(Reel);
    // The window holds no text control: letters reach no command, a Tab
    // moves the focus, and a space presses a button.
    app.type_text("Xyz\t");
    assert!(ran().is_empty());
    assert_eq!(app.focused().map(|found| found.text()).as_deref(), Some("Cut"));
    app.type_text(" ");
    assert_eq!(ran(), [Tape::Cut]);
}

#[test]
fn ctrl_z_undoes_on_a_russian_keyboard_by_its_us_letter() {
    let mut app = TestApp::showing(Reel);
    app.set_layout(KeyboardLayout::Russian);
    app.click(Role::Button, "Add");
    assert_eq!(app.undo_names().len(), 1);
    app.press("Ctrl+Z");
    assert!(app.undo_names().is_empty());
    assert_eq!(app.redo_names().len(), 1);
    app.press("Ctrl+Shift+Z");
    assert_eq!(app.undo_names().len(), 1);
}

#[test]
fn ctrl_z_undoes_on_a_french_keyboard_by_the_key_that_types_z() {
    let mut app = TestApp::showing(Reel);
    app.set_layout(KeyboardLayout::French);
    app.click(Role::Button, "Add");
    app.press("Ctrl+Z");
    assert!(app.undo_names().is_empty());
    assert_eq!(app.redo_names().len(), 1);
}

#[test]
fn ctrl_w_is_the_french_keys_that_the_us_layout_calls_z() {
    let mut app = TestApp::showing(Reel);
    app.set_layout(KeyboardLayout::French);
    app.click(Role::Button, "Add");
    // The key that types W is where the US layout has Z, so it never
    // undoes: it closes the window, as Ctrl+W does, with the step kept.
    assert_eq!(app.undo_names().len(), 1);
    app.press("Ctrl+W");
    assert!(!app.is_running(), "Ctrl+W closes the window");
}

#[test]
fn the_focus_order_is_the_reading_order_and_mirrors_in_a_right_to_left_window() {
    let mut app = TestApp::showing(Reel);
    let (first, name) = focus_at(&mut app);
    assert_eq!(name, "Add");
    app.press("Tab");
    let (second, name) = focus_at(&mut app);
    assert_eq!(name, "Cut");
    assert!(second > first, "left to right, Tab moves right");
    app.set_direction(Direction::RightToLeft);
    app.press("Shift+Tab");
    let (first, name) = focus_at(&mut app);
    assert_eq!(name, "Add");
    app.press("Tab");
    let (second, name) = focus_at(&mut app);
    assert_eq!(name, "Cut");
    assert!(second < first, "right to left, Tab moves left");
    app.press("Tab");
    let (third, name) = focus_at(&mut app);
    assert_eq!(name, "Chime");
    assert!(third < second);
}

#[test]
fn the_sounds_and_haptics_a_command_asked_for_are_read_back_in_order() {
    let mut app = TestApp::showing(Reel);
    assert!(app.sounds().is_empty());
    assert!(app.haptics().is_empty());
    app.click(Role::Button, "Chime");
    assert_eq!(app.sounds(), [Sound::Done]);
    assert!(app.haptics().is_empty());
    app.click(Role::Button, "Tap");
    app.click(Role::Button, "Both");
    assert_eq!(app.sounds(), [Sound::Done, Sound::asset("click"), Sound::Error]);
    assert_eq!(app.haptics(), [Haptic::Alignment, Haptic::LevelChange]);
}
