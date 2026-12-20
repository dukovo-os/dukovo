// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A text control in a window, end to end (section 14.6), on a field
//! that edits a `String` through the editing core: typed keys, the input
//! method's composition, commit and deletion, dead keys, the edit
//! commands by key and palette before the app's own, the clipboard, the
//! primary selection and middle-click paste, the runs of edits that make
//! one undo step and the names those steps read, what the platform is told
//! of the focused field, and the cancel of a key held as the focus moves.

mod field;

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use dukui_platform::{Key, Named};
use dukui_text::edit::{Change, Changes};

use crate::access::{Politeness, Role};
use crate::clipboard::ClipboardData;
use crate::command::Route;
use crate::element::{Act, Element, IntoElement, Kind};
use crate::testing::{Announcement, TestApp};
use crate::widget::{KeyCode, KeyPhase};
use crate::{Attributes, Commands, Component, Cx, Text, button, col};
use field::{FieldKind, NOTHING_SELECTED, forget, keys, shown};

/// The evdev code of the key with the dead acute accent on a US
/// international layout: the apostrophe's.
const ACUTE_KEY: u32 = 40;
/// The evdev code of the key with the dead grave accent: left of 1.
const GRAVE_KEY: u32 = 41;
/// The evdev code of the left Shift.
const SHIFT_KEY: u32 = 42;

thread_local! {
    /// The app's commands that ran, other than the fields' edits.
    static RAN: RefCell<Vec<NoteCommand>> = const { RefCell::new(Vec::new()) };
}

fn ran() -> Vec<NoteCommand> {
    RAN.with_borrow_mut(std::mem::take)
}

/// Which of the note's fields an edit is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Which {
    Title,
    Body,
}

#[derive(Clone, Debug, PartialEq)]
enum NoteCommand {
    Edit(Which, Changes),
    Done,
    /// The app's own Select All, which selects every note.
    SelectNotes,
}

impl Commands for NoteCommand {
    fn id(&self) -> &'static str {
        match self {
            NoteCommand::Edit(..) => "note.edit",
            NoteCommand::Done => "note.done",
            NoteCommand::SelectNotes => "note.select-all",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            NoteCommand::Edit(..) => Attributes::new().internal(),
            NoteCommand::Done => Attributes::new(),
            NoteCommand::SelectNotes => Attributes::new().standard("edit.select-all"),
        }
    }

    fn message(&self) -> Option<Text> {
        match self {
            NoteCommand::Edit(..) => None,
            NoteCommand::Done => Some(Text::verbatim("Done")),
            NoteCommand::SelectNotes => Some(Text::verbatim("Select All Notes")),
        }
    }
}

/// A note's title and body, each in a field, and two buttons.
#[derive(Default)]
struct Note {
    title: String,
    body: String,
}

impl Component for Note {
    type Command = NoteCommand;

    fn view(&self) -> Element<NoteCommand> {
        col![
            field(Which::Title, &self.title),
            field(Which::Body, &self.body),
            button(NoteCommand::Done),
            button(NoteCommand::SelectNotes),
        ]
        .into_element()
    }

    fn run(&mut self, command: NoteCommand, cx: &mut Cx<Note>) {
        match command {
            NoteCommand::Edit(which, changes) => {
                let text = match which {
                    Which::Title => &mut self.title,
                    Which::Body => &mut self.body,
                };
                let undone = inverse(&changes, text);
                changes.apply(text);
                cx.undo(NoteCommand::Edit(which, undone));
            }
            other => RAN.with_borrow_mut(|ran| ran.push(other)),
        }
    }
}

/// The field of `which`, showing `text`.
fn field(which: Which, text: &str) -> Element<NoteCommand> {
    let name = match which {
        Which::Title => "Title",
        Which::Body => "Body",
    };
    let edit = move |changes| Act::new(Rc::new(NoteCommand::Edit(which, changes)), Route::Own);
    let kind = FieldKind { text: text.to_owned(), name, edit: Rc::new(edit) };
    Element::new(Kind::Widget(Rc::new(kind)), Vec::new(), false)
}

/// The changes that take `changes`, made to `before`, back.
fn inverse(changes: &Changes, before: &str) -> Changes {
    let mut moved = 0_isize;
    let undone = changes
        .changes
        .iter()
        .map(|change| {
            let start = change.range.start.saturating_add_signed(moved);
            let added = isize::try_from(change.text.len()).unwrap_or(isize::MAX);
            let taken = isize::try_from(change.range.len()).unwrap_or(isize::MAX);
            moved += added - taken;
            Change {
                range: start..start + change.text.len(),
                text: before[change.range.clone()].to_owned(),
            }
        })
        .collect();
    Changes { changes: undone, ..changes.clone() }
}

fn app() -> TestApp {
    forget();
    ran();
    let mut app = TestApp::showing(Note::default());
    app.settle();
    app
}

/// The value of the field named `name`, once what the app was doing
/// settled: a paste is read off the UI thread.
fn value(app: &mut TestApp, name: &str) -> String {
    app.settle();
    app.find(Role::TextField, name).value()
}

fn focused(app: &mut TestApp) -> Option<String> {
    app.focused().map(|found| found.text())
}

/// Presses the dead acute accent.
fn acute(app: &mut TestApp) {
    app.press_key(&Key::Other(0xfe51), ACUTE_KEY);
}

/// Presses the dead grave accent.
fn grave(app: &mut TestApp) {
    app.press_key(&Key::Other(0xfe50), GRAVE_KEY);
}

fn said(app: &mut TestApp) -> Vec<String> {
    app.announcements().into_iter().map(|Announcement { text, .. }| text).collect()
}

/// The selection the platform was last told of, in the focused field.
fn told_selection(app: &mut TestApp) -> Option<std::ops::Range<usize>> {
    app.told_text_input().map(|state| state.cursor)
}

#[test]
fn the_first_field_has_the_focus_and_typed_keys_go_into_it() {
    let mut app = app();
    assert_eq!(focused(&mut app).as_deref(), Some("Title"));
    app.type_text("Hi there");
    assert_eq!(value(&mut app, "Title"), "Hi there");
    assert_eq!(value(&mut app, "Body"), "");
}

#[test]
fn backspace_and_the_arrows_reach_the_field_as_keys() {
    let mut app = app();
    app.type_text("abc");
    app.press("Left");
    app.press("Backspace");
    assert_eq!(value(&mut app, "Title"), "ac");
}

#[test]
fn ctrl_a_selects_the_fields_text_before_the_apps_select_all() {
    let mut app = app();
    app.type_text("abc");
    app.press("Ctrl+A");
    assert_eq!(told_selection(&mut app), Some(0..3));
    assert_eq!(ran(), []);
    app.click(Role::Button, "Done");
    assert_eq!(ran(), [NoteCommand::Done]);
    app.press("Ctrl+A");
    assert_eq!(ran(), [NoteCommand::SelectNotes]);
}

#[test]
fn a_composition_shows_in_the_field_until_the_input_method_commits_it() {
    let mut app = app();
    app.type_text("Hi ");
    app.compose("にほん");
    assert_eq!(shown("Title"), "Hi にほん");
    assert_eq!(value(&mut app, "Title"), "Hi ");
    app.commit("日本");
    assert_eq!(shown("Title"), "Hi 日本");
    assert_eq!(value(&mut app, "Title"), "Hi 日本");
}

#[test]
fn an_input_methods_text_alone_is_undone_as_typing() {
    let mut app = app();
    app.compose("にほん");
    app.commit("日本");
    assert_eq!(app.undo_label(), "Undo Typing");
    app.press("Ctrl+Z");
    assert_eq!(value(&mut app, "Title"), "");
    assert_eq!(app.redo_label(), "Redo Typing");
}

#[test]
fn an_empty_composition_takes_the_one_shown_away() {
    let mut app = app();
    app.compose("にほん");
    app.compose("");
    assert_eq!(shown("Title"), "");
    assert_eq!(value(&mut app, "Title"), "");
}

#[test]
fn a_dead_key_shows_its_accent_and_puts_it_on_the_letter_after_it() {
    let mut app = app();
    app.type_text("caf");
    acute(&mut app);
    assert_eq!(shown("Title"), "caf´");
    assert_eq!(value(&mut app, "Title"), "caf");
    app.type_text("e");
    assert_eq!(shown("Title"), "café");
    assert_eq!(value(&mut app, "Title"), "café");
}

#[test]
fn a_dead_key_before_a_letter_it_does_not_compose_with_types_both() {
    let mut app = app();
    acute(&mut app);
    app.type_text("q");
    assert_eq!(value(&mut app, "Title"), "´q");
}

#[test]
fn a_dead_key_pressed_twice_types_its_accent_alone() {
    let mut app = app();
    grave(&mut app);
    grave(&mut app);
    assert_eq!(value(&mut app, "Title"), "`");
}

#[test]
fn a_dead_key_composes_with_a_capital_letter() {
    let mut app = app();
    acute(&mut app);
    app.type_text("E");
    assert_eq!(value(&mut app, "Title"), "É");
}

#[test]
fn shift_pressed_on_the_way_to_a_capital_leaves_the_accent_waiting() {
    let mut app = app();
    acute(&mut app);
    app.press_key(&Key::Named(Named::Shift), SHIFT_KEY);
    assert_eq!(shown("Title"), "´");
    app.type_text("e");
    assert_eq!(value(&mut app, "Title"), "é");
}

#[test]
fn escape_takes_a_dead_keys_accent_back() {
    let mut app = app();
    acute(&mut app);
    app.press("Escape");
    assert_eq!(shown("Title"), "");
    app.type_text("e");
    assert_eq!(value(&mut app, "Title"), "e");
}

#[test]
fn a_dead_key_types_nothing_where_the_focus_takes_no_text() {
    let mut app = app();
    app.click(Role::Button, "Done");
    ran();
    acute(&mut app);
    app.click(Role::TextField, "Title");
    app.type_text("e");
    assert_eq!(value(&mut app, "Title"), "e");
}

#[test]
fn the_focus_leaving_a_field_ends_its_composition() {
    let mut app = app();
    app.compose("にほん");
    app.press("Tab");
    assert_eq!(focused(&mut app).as_deref(), Some("Body"));
    assert_eq!(shown("Title"), "");
    assert_eq!(value(&mut app, "Title"), "");
    acute(&mut app);
    assert_eq!(shown("Body"), "´");
    app.click(Role::Button, "Done");
    assert_eq!(shown("Body"), "");
}

#[test]
fn the_input_method_deletes_around_the_caret_by_its_bytes_as_characters() {
    let mut app = app();
    app.type_text("café");
    // "é" is two bytes, and one character.
    app.delete_around(2, 0);
    assert_eq!(value(&mut app, "Title"), "caf");
}

#[test]
fn a_byte_count_that_ends_inside_a_character_takes_the_whole_character() {
    let mut app = app();
    app.type_text("cafée");
    app.press("Left");
    app.delete_around(1, 0);
    assert_eq!(value(&mut app, "Title"), "cafe");
}

#[test]
fn ctrl_v_pastes_the_clipboards_text_at_the_caret_as_a_step_of_its_own() {
    let mut app = app();
    app.set_clipboard(&ClipboardData::text("world"));
    app.type_text("hello ");
    app.paste();
    assert_eq!(value(&mut app, "Title"), "hello world");
    assert_eq!(app.undo_names(), ["Undo Paste", "Undo Typing"]);
}

#[test]
fn a_paste_with_no_text_on_the_clipboard_changes_nothing() {
    let mut app = app();
    app.type_text("hello");
    app.set_clipboard(&ClipboardData::image(vec![0x89, b'P', b'N', b'G']));
    app.paste();
    assert_eq!(value(&mut app, "Title"), "hello");
}

#[test]
fn copy_puts_the_selection_on_the_clipboard_and_says_so() {
    let mut app = app();
    app.type_text("abc");
    app.press("Ctrl+A");
    app.press("Ctrl+C");
    let copied = app.clipboard().expect("the copy is on the clipboard");
    assert_eq!(copied.as_text(), Some("abc"));
    assert_eq!(value(&mut app, "Title"), "abc");
    let said = app.announcements();
    assert_eq!(
        said.last(),
        Some(&Announcement { text: "Copied".to_owned(), politeness: Politeness::Polite })
    );
}

#[test]
fn cut_takes_the_selection_to_the_clipboard_as_a_step_of_its_own() {
    let mut app = app();
    app.type_text("abc");
    app.press("Ctrl+A");
    app.press("Ctrl+X");
    assert_eq!(value(&mut app, "Title"), "");
    let cut = app.clipboard().expect("the cut text is on the clipboard");
    assert_eq!(cut.as_text(), Some("abc"));
    assert_eq!(app.undo_label(), "Undo Cut");
    app.press("Ctrl+Z");
    assert_eq!(value(&mut app, "Title"), "abc");
}

#[test]
fn copy_with_nothing_selected_says_why_and_copies_nothing() {
    let mut app = app();
    app.type_text("abc");
    app.press("Ctrl+C");
    assert_eq!(app.clipboard(), None);
    assert_eq!(said(&mut app).last().map(String::as_str), Some(NOTHING_SELECTED));
}

#[test]
fn a_run_of_typing_is_one_step_that_one_undo_takes_back() {
    let mut app = app();
    app.type_text("hello");
    assert_eq!(app.undo_names(), ["Undo Typing"]);
    assert_eq!(app.undo_label(), "Undo Typing");
    app.press("Ctrl+Z");
    assert_eq!(value(&mut app, "Title"), "");
    assert_eq!(app.undo_label(), "Undo");
    assert_eq!(app.redo_label(), "Redo Typing");
    app.press("Ctrl+Shift+Z");
    assert_eq!(value(&mut app, "Title"), "hello");
}

#[test]
fn typing_after_a_click_elsewhere_is_a_step_of_its_own() {
    let mut app = app();
    app.type_text("abc");
    app.click(Role::Button, "Done");
    app.click(Role::TextField, "Title");
    app.type_text("def");
    assert_eq!(value(&mut app, "Title"), "abcdef");
    assert_eq!(app.undo_names(), ["Undo Typing", "Undo Typing"]);
    app.press("Ctrl+Z");
    assert_eq!(value(&mut app, "Title"), "abc");
}

#[test]
fn deleting_after_typing_is_a_step_of_its_own() {
    let mut app = app();
    app.type_text("abc");
    app.press("Backspace");
    assert_eq!(app.undo_names(), ["Undo Delete", "Undo Typing"]);
}

#[test]
fn typing_in_another_field_is_a_step_of_its_own() {
    let mut app = app();
    app.type_text("abc");
    app.press("Tab");
    app.type_text("def");
    assert_eq!(app.undo_names(), ["Undo Typing", "Undo Typing"]);
    app.press("Ctrl+Z");
    assert_eq!(value(&mut app, "Body"), "");
    assert_eq!(value(&mut app, "Title"), "abc");
}

#[test]
fn a_pause_of_more_than_a_second_ends_a_run_even_within_a_word() {
    let mut app = app();
    app.type_text("ab");
    app.advance(Duration::from_millis(1_200));
    app.type_text("cd");
    assert_eq!(app.undo_names(), ["Undo Typing", "Undo Typing"]);
}

#[test]
fn a_half_second_pause_ends_a_run_at_a_words_end_and_not_within_a_word() {
    let mut app = app();
    app.type_text("ab");
    app.advance(Duration::from_millis(600));
    app.type_text("cd");
    assert_eq!(app.undo_names(), ["Undo Typing"]);
    app.advance(Duration::from_millis(600));
    app.type_text(" ef");
    assert_eq!(app.undo_names(), ["Undo Typing", "Undo Typing"]);
}

#[test]
fn the_platform_is_told_of_the_focused_field_and_its_selection() {
    let mut app = app();
    app.type_text("abc");
    let told = app.told_text_input().expect("the focused field is told");
    assert_eq!(told.surrounding, "abc");
    assert_eq!(told.cursor, 3..3);
}

#[test]
fn the_platform_is_told_again_only_when_what_it_was_told_changed() {
    let mut app = app();
    app.type_text("abc");
    let mut marked = app.told_text_input().expect("the focused field is told");
    marked.surrounding = "marked".to_owned();
    app.overwrite_told_text_input(&marked);
    app.click(Role::TextField, "Title");
    assert_eq!(app.told_text_input().map(|told| told.surrounding).as_deref(), Some("marked"));
    app.type_text("d");
    assert_eq!(app.told_text_input().map(|told| told.surrounding).as_deref(), Some("abcd"));
}

#[test]
fn the_platform_hears_no_field_has_the_focus_once_it_leaves_them() {
    let mut app = app();
    assert!(app.told_text_input().is_some());
    app.click(Role::Button, "Done");
    assert_eq!(app.told_text_input(), None);
}

#[test]
fn a_middle_click_does_not_paste_while_middle_click_paste_is_off() {
    let mut app = app();
    app.offer_primary_selection("world");
    app.middle_click(Role::TextField, "Title");
    assert_eq!(value(&mut app, "Title"), "");
}

#[test]
fn a_middle_click_pastes_the_primary_selection_where_it_puts_the_caret() {
    let mut app = app();
    app.set_middle_click_paste(true);
    app.type_text("ab");
    app.press("Left");
    app.press("Left");
    app.offer_primary_selection("world");
    // The middle of the field is past the end of its text.
    app.middle_click(Role::TextField, "Title");
    assert_eq!(value(&mut app, "Title"), "abworld");
    assert_eq!(app.undo_label(), "Undo Paste");
}

#[test]
fn a_middle_click_in_the_field_that_holds_the_selection_pastes_it_there() {
    let mut app = app();
    app.set_middle_click_paste(true);
    app.type_text("ab");
    app.press("Ctrl+A");
    assert_eq!(app.primary_selection().as_deref(), Some("ab"));
    // The press puts the caret past the end of the text, which takes the
    // field's selection back: the paste reads it all the same.
    app.middle_click(Role::TextField, "Title");
    assert_eq!(value(&mut app, "Title"), "abab");
    assert_eq!(app.primary_selection().as_deref(), Some("ab"));
}

#[test]
fn the_caret_is_told_in_the_window_s_points_which_the_text_size_is_in_and_the_scale_is_not() {
    let mut app = app();
    app.type_text("abc");
    let plain = app.told_text_input().expect("the focused field is told").caret;
    app.set_text_size(150);
    app.set_scale(2.0);
    let larger = app.told_text_input().expect("the focused field is told").caret;
    let half_again = |before: u32| (f64::from(before) * 1.5).round() as u32;
    assert!(plain.height >= 10, "{plain:?}");
    assert!(larger.height.abs_diff(half_again(plain.height)) <= 1, "{plain:?} then {larger:?}");
    assert!(larger.y.abs_diff(half_again(plain.y)) <= 1, "{plain:?} then {larger:?}");
}

#[test]
fn the_focus_and_the_caret_are_told_for_a_magnifier_and_follow_the_typing() {
    let mut app = app();
    app.type_text("a");
    let first = app.told_spots();
    let (field, caret) =
        (first.focus.expect("a field has the focus"), first.caret.expect("it has a caret"));
    // The caret lies in the field, a line no wider than a point or two.
    assert!(caret.x >= field.x && caret.x + caret.width <= field.x + field.width, "{first:?}");
    assert!(caret.y >= field.y && caret.y + caret.height <= field.y + field.height, "{first:?}");
    assert!((1..=2).contains(&caret.width) && caret.height >= 10, "{first:?}");
    app.type_text("bcd");
    let later = app.told_spots();
    assert_eq!(later.focus, first.focus);
    assert!(later.caret.expect("it has a caret").x > caret.x, "{first:?} then {later:?}");
}

#[test]
fn a_control_that_takes_no_text_is_told_with_its_place_and_no_caret() {
    let mut app = app();
    app.type_text("a");
    let title = app.told_spots();
    app.press("Tab");
    app.press("Tab");
    let done = app.told_spots();
    assert_eq!(focused(&mut app).as_deref(), Some("Done"));
    assert!(done.focus.is_some_and(|button| button.y > title.focus.unwrap().y), "{done:?}");
    assert_eq!(done.caret, None);
}

#[test]
fn the_caret_is_told_to_the_magnifier_where_the_input_method_is_told_it_is() {
    let mut app = app();
    app.type_text("ab");
    let spot = app.told_spots().caret;
    let told = app.told_text_input().expect("a field has the focus").caret;
    assert_eq!(spot, Some(told));
}

#[test]
fn the_spots_are_told_again_only_when_one_moved() {
    let mut app = app();
    app.type_text("a");
    let told = app.times_spots_told();
    // The caret is at the end already.
    app.press("End");
    assert_eq!(app.times_spots_told(), told, "nothing moved");
    app.type_text("b");
    assert_eq!(app.times_spots_told(), told + 1, "the caret moved");
}

/// A window whose one control is gone once it is pressed.
#[derive(Default)]
struct Goes {
    gone: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct Go;

impl Commands for Go {
    fn id(&self) -> &'static str {
        "goes.go"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim("Go"))
    }
}

impl Component for Goes {
    type Command = Go;

    fn view(&self) -> Element<Go> {
        if self.gone {
            col![crate::text(Text::verbatim("Gone"))].into_element()
        } else {
            col![button(Go)].into_element()
        }
    }

    fn run(&mut self, Go: Go, _: &mut Cx<Goes>) {
        self.gone = true;
    }
}

#[test]
fn with_the_focused_control_gone_no_focus_is_told() {
    let mut app = TestApp::showing(Goes::default());
    app.press("Tab");
    assert!(app.told_spots().focus.is_some(), "the button has the focus");
    app.press("Space");
    assert_eq!(app.told_spots(), dukui_platform::Spots::default());
}

#[test]
fn the_spots_are_told_in_the_window_s_points_which_the_text_size_is_in() {
    let mut app = app();
    app.type_text("abc");
    let plain = app.told_spots().focus.expect("a field has the focus");
    app.set_text_size(150);
    app.set_scale(2.0);
    let larger = app.told_spots().focus.expect("a field has the focus");
    let half_again = |before: u32| (f64::from(before) * 1.5).round() as u32;
    assert!(larger.height.abs_diff(half_again(plain.height)) <= 1, "{plain:?} then {larger:?}");
    assert!(larger.y.abs_diff(half_again(plain.y)) <= 1, "{plain:?} then {larger:?}");
}

#[test]
fn a_selection_made_leftward_is_told_with_its_caret_at_its_start() {
    let mut app = app();
    app.type_text("abc");
    app.press("Shift+Left");
    app.press("Shift+Left");
    assert_eq!(told_selection(&mut app), Some(std::ops::Range { start: 3, end: 1 }));
}

#[test]
fn a_selection_is_offered_as_the_primary_selection_while_middle_click_paste_is_on() {
    let mut app = app();
    app.type_text("abc");
    app.press("Ctrl+A");
    assert_eq!(app.primary_selection(), None);
    app.set_middle_click_paste(true);
    app.press("Right");
    app.press("Ctrl+A");
    assert_eq!(app.primary_selection().as_deref(), Some("abc"));
}

#[test]
fn the_palette_lists_the_fields_edit_commands_and_the_step_undo_would_take_back() {
    let mut app = app();
    app.type_text("abc");
    app.press("Ctrl+Shift+P");
    app.expect(Role::Dialog, "Command Palette");
    for label in ["Cut", "Copy", "Paste", "Paste as Text", "Select All", "Delete"] {
        app.expect(Role::ListItem, label);
    }
    app.type_text("undo");
    app.expect(Role::ListItem, "Undo Typing");
}

#[test]
fn select_all_from_the_palette_reaches_the_field_with_the_focus_back() {
    let mut app = app();
    app.type_text("abc");
    app.press("Ctrl+Shift+P");
    app.type_text("select all");
    app.press("Enter");
    app.expect_none(Role::Dialog, "Command Palette");
    assert_eq!(focused(&mut app).as_deref(), Some("Title"));
    assert_eq!(told_selection(&mut app), Some(0..3));
    assert_eq!(ran(), []);
}

#[test]
fn a_key_held_as_the_focus_moves_is_canceled_to_the_field_that_lost_it() {
    let mut app = app();
    keys();
    app.press("Tab");
    assert_eq!(focused(&mut app).as_deref(), Some("Body"));
    assert_eq!(
        keys(),
        [("Title", KeyPhase::Down, KeyCode::Tab), ("Title", KeyPhase::Cancel, KeyCode::Tab)]
    );
    // The next key goes to the field with the focus as usual.
    app.press("Tab");
    assert_eq!(
        keys(),
        [("Body", KeyPhase::Down, KeyCode::Tab), ("Body", KeyPhase::Cancel, KeyCode::Tab)]
    );
}
