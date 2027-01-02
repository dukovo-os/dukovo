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
use crate::widget::KeyCode;
use crate::{Attributes, Commands, Component, Cx, GameKeys, Text, button, button_row, col, text};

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
            Tape::Cut => Attributes::new().shortcuts(&["Ctrl+J"]),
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

/// A game's help, which names its keys.
#[derive(Default)]
struct Help;

impl Component for Help {
    type Command = Tape;

    fn view(&self) -> Element<Tape> {
        col![
            text(KeyCode::KeyW.label()),
            text(KeyCode::KeyY.label()),
            text(KeyCode::Minus.label()),
            text(KeyCode::ShiftLeft.label()),
        ]
        .into_element()
    }

    fn run(&mut self, _command: Tape, _cx: &mut Cx<Help>) {}
}

#[test]
fn a_key_is_labeled_with_what_it_shows_on_the_persons_layout() {
    for (layout, shown) in [
        (KeyboardLayout::Us, ["W", "Y", "-"]),
        (KeyboardLayout::German, ["W", "Z", "ß"]),
        (KeyboardLayout::French, ["Z", "Y", "-"]),
    ] {
        let mut app = TestApp::showing(Help);
        app.set_layout(layout);
        for label in shown {
            assert!(app.has(Role::Label, label), "{layout:?} shows no {label}");
        }
        assert!(app.has(Role::Label, "Left Shift"));
    }
}

#[test]
fn a_view_that_shows_a_label_follows_a_change_of_layout() {
    let mut app = TestApp::showing(Help);
    assert!(app.has(Role::Label, "W"));
    app.set_layout(KeyboardLayout::French);
    assert!(app.has(Role::Label, "Z") && !app.has(Role::Label, "W"));
    app.set_layout(KeyboardLayout::Us);
    assert!(app.has(Role::Label, "W") && !app.has(Role::Label, "Z"));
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

/// A page with an Escape of its own, a part of it with another, a part of
/// that with a third, and a field beside them.
#[derive(Default)]
struct Parts {
    /// The parts that show: the outer one, and the inner one inside it.
    open: u8,
    words: String,
}

#[derive(Clone, Debug, PartialEq)]
enum PartsCommand {
    Open(u8),
    Type(String),
    Home,
}

impl Commands for PartsCommand {
    fn id(&self) -> &'static str {
        match self {
            PartsCommand::Open(_) => "parts.open",
            PartsCommand::Type(_) => "parts.type",
            PartsCommand::Home => "parts.home",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            PartsCommand::Home => Attributes::new().shortcuts(&["Escape"]),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(Text::data(self.id()))
    }
}

impl crate::command::SetsValue<String> for PartsCommand {
    fn with_value(self, words: String) -> PartsCommand {
        PartsCommand::Type(words)
    }
}

impl Component for Parts {
    type Command = PartsCommand;

    fn view(&self) -> Element<PartsCommand> {
        let inner =
            (self.open > 1).then(|| text(Text::verbatim("Inner")).on_escape(PartsCommand::Open(1)));
        let outer = (self.open > 0)
            .then(|| col![text(Text::verbatim("Outer")), inner].on_escape(PartsCommand::Open(0)));
        col![
            button(PartsCommand::Home),
            crate::text_field(&self.words, PartsCommand::Type)
                .on_cancel(PartsCommand::Type(String::new())),
            outer
        ]
    }

    fn run(&mut self, command: PartsCommand, _: &mut Cx<Parts>) {
        match command {
            PartsCommand::Open(parts) => self.open = parts,
            PartsCommand::Type(words) => self.words = words,
            PartsCommand::Home => self.words = "home".to_owned(),
        }
    }
}

#[test]
fn escape_goes_to_the_inmost_part_that_shows_before_the_window_s_own() {
    let mut app = TestApp::showing(Parts { open: 2, words: String::new() });
    app.press("Escape");
    app.expect_none(Role::Label, "Inner");
    app.expect(Role::Label, "Outer");
    app.press("Escape");
    app.expect_none(Role::Label, "Outer");
    assert_eq!(app.find(Role::TextField, "parts.type").value(), "");
    app.press("Escape");
    assert_eq!(app.find(Role::TextField, "parts.type").value(), "home");
}

#[test]
fn a_field_that_takes_escape_comes_before_a_part_of_the_window() {
    let mut app = TestApp::showing(Parts { open: 1, words: String::new() });
    app.click(Role::TextField, "parts.type");
    app.type_text("ab");
    app.press("Escape");
    app.expect(Role::Label, "Outer");
    assert_eq!(app.find(Role::TextField, "parts.type").value(), "");
    // The keyboard on a button, which has no use for the key.
    app.press("Shift+Tab");
    app.press("Escape");
    app.expect_none(Role::Label, "Outer");
}

/// What a person chose a key for.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Deed {
    Pause,
    Look,
}

/// A page that hears the keys a person chose, with a field and a shortcut of
/// its own.
struct Paused {
    keys: GameKeys<Deed>,
    /// Whether the page hears them only once its shortcut ran.
    late: bool,
    /// What came, in order, but for what was typed.
    came: String,
    words: String,
}

#[derive(Clone, Debug, PartialEq)]
enum PausedCommand {
    GoOn,
    Look,
    Knit,
    Type(String),
}

impl Commands for PausedCommand {
    fn id(&self) -> &'static str {
        match self {
            PausedCommand::GoOn => "paused.go-on",
            PausedCommand::Look => "paused.look",
            PausedCommand::Knit => "paused.knit",
            PausedCommand::Type(_) => "paused.type",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            PausedCommand::Knit => Attributes::new().shortcuts(&["K"]),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(Text::data(self.id()))
    }
}

impl crate::command::SetsValue<String> for PausedCommand {
    fn with_value(self, words: String) -> PausedCommand {
        PausedCommand::Type(words)
    }
}

impl Component for Paused {
    type Command = PausedCommand;

    fn view(&self) -> Element<PausedCommand> {
        let hears = text(Text::verbatim("Paused"))
            .on_key_of(&self.keys, Deed::Pause, PausedCommand::GoOn)
            .on_key_of(&self.keys, Deed::Look, PausedCommand::Look);
        col![
            button(PausedCommand::Knit),
            crate::text_field(&self.words, PausedCommand::Type),
            (!self.late || !self.came.is_empty()).then_some(hears),
            text(Text::data(&format!("Came:{}", self.came))),
        ]
    }

    fn run(&mut self, command: PausedCommand, _: &mut Cx<Paused>) {
        match command {
            PausedCommand::Type(words) => self.words = words,
            other => {
                self.came.push(' ');
                self.came.push_str(other.id().trim_start_matches("paused."));
            }
        }
    }
}

fn paused() -> TestApp {
    let keys = GameKeys::new([(Deed::Pause, [KeyCode::KeyK]), (Deed::Look, [KeyCode::KeyL])]);
    TestApp::showing(Paused { keys, late: false, came: String::new(), words: String::new() })
}

#[test]
fn an_element_hears_the_keys_the_person_chose_before_a_shortcut_of_the_same_key() {
    let mut app = paused();
    app.press_code(KeyCode::KeyK);
    app.press_code(KeyCode::KeyL);
    app.expect(Role::Label, "Came: go-on look");
    app.press("Ctrl+L");
    app.expect(Role::Label, "Came: go-on look");
}

#[test]
fn a_key_a_person_chose_for_a_game_sends_one_command_however_long_it_is_held() {
    let mut app = paused();
    app.hold("K", 5);
    app.expect(Role::Label, "Came: go-on");
    app.press("K");
    app.expect(Role::Label, "Came: go-on go-on");
}

#[test]
fn a_key_held_as_a_part_comes_that_hears_it_does_nothing_there_until_it_is_pressed_anew() {
    let keys = GameKeys::new([(Deed::Pause, [KeyCode::KeyK]), (Deed::Look, [KeyCode::KeyL])]);
    let (came, words) = (String::new(), String::new());
    let mut app = TestApp::showing(Paused { keys, late: true, came, words });
    app.hold("K", 5);
    app.expect(Role::Label, "Came: knit");
    app.press("K");
    app.expect(Role::Label, "Came: knit go-on");
}

#[test]
fn a_field_with_the_keyboard_has_the_letter_that_a_person_chose_for_a_game() {
    let mut app = paused();
    app.click(Role::TextField, "paused.type");
    app.type_text("k");
    assert_eq!(app.find(Role::TextField, "paused.type").value(), "k");
    app.expect(Role::Label, "Came:");
}

#[test]
fn a_person_s_keys_reach_the_command_and_the_app_s_own_no_longer_do() {
    let mut app = TestApp::showing(Reel);
    ran();
    app.press("Ctrl+J");
    assert_eq!(ran(), [Tape::Cut]);
    // The person's choice goes before the app's own, which has the key too.
    app.set_command_keys("tape.comment", &["Ctrl+J"]);
    app.press("Ctrl+K Ctrl+C");
    assert_eq!(ran(), []);
    app.press("Ctrl+J");
    assert_eq!(ran(), [Tape::Comment]);
    app.set_command_keys("tape.comment", &[]);
    app.press("Ctrl+K Ctrl+C");
    assert_eq!(ran(), []);
    app.press("Ctrl+J");
    assert_eq!(ran(), [Tape::Cut]);
}
