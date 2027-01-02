// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `text_editor`: the edits it sends and how the app's document answers,
//! the undo steps they make, and the cursor across a change the editor did
//! not make.

use std::ops::Range;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use dukui_platform::Key;

use crate::access::{Action, Role};
use crate::clipboard::ClipboardData;
use crate::layout::Vector;
use crate::testing::{TestApp, budget};
use crate::{
    Attributes, CommandState, Commands, Component, Cx, Edit, EditKind, Element, IntoElement,
    SetsValue, Text, TextDocument, col, text_editor,
};

use super::node;
use crate::style::{NamedColor, Token};

/// The commands of `Notes`.
#[derive(Clone, Debug, PartialEq)]
enum Note {
    /// The person's edit of the notes.
    Edit(Edit),
    /// The app's own edit, which puts text before the notes.
    Prepend(String),
    /// The app's own edit, which puts text at a byte of the notes.
    Insert(usize, String),
    /// A document made afresh in place of the notes.
    Replace(String),
    /// The app finds bytes of the log.
    Find(Range<usize>),
    /// Space closes the window.
    Close,
}

impl Commands for Note {
    fn id(&self) -> &'static str {
        match self {
            Note::Edit(_) => "notes.edit",
            Note::Prepend(_) => "notes.prepend",
            Note::Insert(..) => "notes.insert",
            Note::Replace(_) => "notes.replace",
            Note::Find(_) => "notes.find",
            Note::Close => "notes.close",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            Note::Edit(_) | Note::Find(_) => Attributes::new().internal(),
            Note::Prepend(_) | Note::Insert(..) | Note::Replace(_) => Attributes::new(),
            Note::Close => Attributes::new().shortcuts(&["Space"]),
        }
    }

    fn message(&self) -> Option<Text> {
        match self {
            Note::Edit(_) | Note::Find(_) => None,
            Note::Prepend(_) => Some(Text::verbatim("Prepend")),
            Note::Insert(..) => Some(Text::verbatim("Insert")),
            Note::Replace(_) => Some(Text::verbatim("Replace")),
            Note::Close => Some(Text::verbatim("Close")),
        }
    }
}

impl SetsValue<Edit> for Note {
    fn with_value(self, value: Edit) -> Note {
        match self {
            Note::Edit(_) => Note::Edit(value),
            other => panic!("{other:?} has no edit"),
        }
    }
}

/// Notes in an editor, and a log beside them that can only be read.
struct Notes {
    notes: TextDocument,
    log: TextDocument,
    found: Option<Range<usize>>,
}

impl Component for Notes {
    type Command = Note;

    fn view(&self) -> Element<Note> {
        col![
            text_editor(&self.notes, Note::Edit).accessible_name(Text::verbatim("Notes")),
            text_editor(&self.log, Note::Edit)
                .accessible_name(Text::verbatim("Log"))
                .chosen(self.found.clone())
                .read_only(true),
        ]
        .into_element()
    }

    fn run(&mut self, command: Note, cx: &mut Cx<Notes>) {
        match command {
            // The notes take no `#`: an edit that types one is refused.
            Note::Edit(edit) if edit.ranges().iter().any(|(_, text)| text.contains('#')) => {}
            // As a field of codes does, the app writes "new" in capitals.
            Note::Edit(edit) if edit.ranges().iter().any(|(_, text)| text.starts_with("new")) => {
                let ranges = edit.ranges().iter();
                let shouted = ranges.map(|(range, text)| (range.clone(), text.to_uppercase()));
                let shouted = Edit::new(shouted.collect(), EditKind::Replace, false);
                if let Ok(inverse) = self.notes.apply(shouted) {
                    cx.undo(Note::Edit(inverse));
                }
            }
            Note::Edit(edit) => {
                if let Ok(inverse) = self.notes.apply(edit) {
                    cx.undo(Note::Edit(inverse));
                }
            }
            Note::Prepend(text) => {
                if let Ok(inverse) = self.notes.apply(Edit::replace(0..0, text)) {
                    cx.undo(Note::Edit(inverse));
                }
            }
            Note::Insert(at, text) => {
                if let Ok(inverse) = self.notes.apply(Edit::replace(at..at, text)) {
                    cx.undo(Note::Edit(inverse));
                }
            }
            Note::Replace(text) => self.notes = TextDocument::from(text),
            Note::Find(range) => self.found = Some(range),
            Note::Close => {}
        }
    }
}

fn notes(text: &str) -> TestApp {
    let mut app = TestApp::showing(Notes {
        notes: TextDocument::from(text),
        log: TextDocument::from("started\nready"),
        found: None,
    });
    app.settle();
    app
}

fn text(app: &mut TestApp, name: &str) -> String {
    app.find(Role::TextField, name).value()
}

fn selection(app: &mut TestApp, name: &str) -> Option<[u32; 4]> {
    node(app, Role::TextField, name).selection
}

fn caret(app: &mut TestApp, name: &str) -> Option<[u32; 2]> {
    node(app, Role::TextField, name).caret
}

#[test]
fn typing_shows_the_text_and_the_app_applies_each_edit() {
    let mut app = notes("");
    app.click(Role::TextField, "Notes");
    app.type_text("Ada");
    assert_eq!(text(&mut app, "Notes"), "Ada");
}

#[test]
fn an_edit_the_app_changes_lays_the_text_out_as_the_app_has_it() {
    let before = (0..200).map(|at| format!("line {at:03}\n")).collect::<Vec<_>>().concat();
    let mut app = notes(&before);
    app.click(Role::TextField, "Notes");
    app.press("Ctrl+Home");
    app.press("Down");
    // As long as a line, so that paragraphs left where the pasted text
    // would have pushed them twice fall on other lines.
    app.set_clipboard(&ClipboardData::text("new line\n"));
    app.press("Ctrl+V");
    app.settle();
    let after = text(&mut app, "Notes");
    assert!(after.starts_with("line 000\nNEW LINE\nline 001"), "{after:?}");
    let shown = node(&mut app, Role::TextField, "Notes").lines;
    drop(app);
    let mut fresh = notes(&after);
    let afresh = node(&mut fresh, Role::TextField, "Notes").lines;
    assert_eq!(shown, afresh);
}

#[test]
fn enter_breaks_the_line() {
    let mut app = notes("");
    app.click(Role::TextField, "Notes");
    app.type_text("one");
    app.press("Enter");
    app.type_text("two");
    assert_eq!(text(&mut app, "Notes"), "one\ntwo");
    assert_eq!(node(&mut app, Role::TextField, "Notes").lines, ["one", "two"]);
}

#[test]
fn typing_is_undone_in_steps_that_a_click_elsewhere_ends() {
    let mut app = notes("");
    // Focused by the reader's request, so that the click on the notes
    // below is the first on them and not the second of a double click.
    app.find(Role::TextField, "Notes").perform(Action::Focus);
    app.type_text("foo");
    app.click(Role::TextField, "Log");
    app.click(Role::TextField, "Notes");
    app.type_text("bar");
    assert_eq!(text(&mut app, "Notes"), "foobar");
    assert_eq!(app.undo_label(), "Undo Typing");
    app.press("Ctrl+z");
    assert_eq!(text(&mut app, "Notes"), "foo");
    assert_eq!(app.undo_label(), "Undo Typing");
    app.press("Ctrl+z");
    assert_eq!(text(&mut app, "Notes"), "");
    assert_eq!(app.redo_label(), "Redo Typing");
}

#[test]
fn undoing_a_long_run_of_typing_puts_the_caret_where_it_began_and_a_redo_where_it_ended() {
    let mut app = notes("Notes: ");
    app.click(Role::TextField, "Notes");
    app.press("Ctrl+End");
    app.type_text(&"typing ".repeat(100));
    app.press("Home");
    app.press("Ctrl+z");
    assert_eq!(text(&mut app, "Notes"), "Notes: ");
    assert_eq!((caret(&mut app, "Notes"), selection(&mut app, "Notes")), (Some([0, 7]), None));
    app.press("Ctrl+Shift+z");
    assert_eq!(text(&mut app, "Notes").len(), 707);
    let rows = node(&mut app, Role::TextField, "Notes").lines;
    let end = [rows.len() as u32 - 1, rows.last().map_or(0, String::len) as u32];
    assert_eq!(caret(&mut app, "Notes"), Some(end));
}

#[test]
fn a_redo_makes_the_typing_again() {
    let mut app = notes("");
    app.click(Role::TextField, "Notes");
    app.type_text("foo");
    app.press("Ctrl+z");
    assert_eq!(text(&mut app, "Notes"), "");
    app.press("Ctrl+Shift+z");
    assert_eq!(text(&mut app, "Notes"), "foo");
    assert_eq!(selection(&mut app, "Notes"), Some([0, 2, 0, 3]));
}

#[test]
fn undoing_a_deletion_selects_the_text_it_brings_back() {
    let mut app = notes("hello world");
    app.click(Role::TextField, "Notes");
    app.press("Ctrl+a");
    app.press("Backspace");
    assert_eq!(text(&mut app, "Notes"), "");
    app.press("Ctrl+z");
    assert_eq!(text(&mut app, "Notes"), "hello world");
    assert_eq!(selection(&mut app, "Notes"), Some([0, 0, 0, 11]));
    assert_eq!(app.undo_label(), "Undo");
}

#[test]
fn the_cursor_stays_with_its_text_across_an_edit_the_editor_did_not_make() {
    let mut app = notes("hello world");
    app.click(Role::TextField, "Notes");
    app.press("End");
    app.press("Left");
    assert_eq!(caret(&mut app, "Notes"), Some([0, 10]));
    app.run(Note::Prepend(">> ".into()));
    assert_eq!(text(&mut app, "Notes"), ">> hello world");
    assert_eq!(caret(&mut app, "Notes"), Some([0, 13]));
}

#[test]
fn a_selection_stays_with_its_text_across_an_edit_the_editor_did_not_make() {
    let mut app = notes("hello world");
    app.click(Role::TextField, "Notes");
    app.press("Home");
    app.press("Right");
    app.press("Shift+Right");
    app.press("Shift+Right");
    app.run(Note::Prepend("> ".into()));
    assert_eq!(selection(&mut app, "Notes"), Some([0, 3, 0, 5]));
}

#[test]
fn a_document_made_afresh_keeps_the_cursor_on_its_line_and_column() {
    let mut app = notes("one\ntwo\nthree");
    app.click(Role::TextField, "Notes");
    app.press("Ctrl+End");
    app.press("Left");
    app.press("Left");
    assert_eq!(caret(&mut app, "Notes"), Some([2, 3]));
    app.run(Note::Replace("uno\ndos\ntr".into()));
    assert_eq!(text(&mut app, "Notes"), "uno\ndos\ntr");
    assert_eq!(caret(&mut app, "Notes"), Some([2, 2]));
}

#[test]
fn typing_after_an_edit_the_editor_did_not_make_goes_where_the_cursor_is() {
    let mut app = notes("world");
    app.click(Role::TextField, "Notes");
    app.press("End");
    app.run(Note::Prepend("hello ".into()));
    app.type_text("!");
    assert_eq!(text(&mut app, "Notes"), "hello world!");
}

#[test]
fn undo_still_works_across_an_edit_the_editor_did_not_make() {
    let mut app = notes("");
    app.click(Role::TextField, "Notes");
    app.type_text("b");
    app.run(Note::Prepend("a".into()));
    app.press("Ctrl+z");
    assert_eq!(text(&mut app, "Notes"), "b");
    app.press("Ctrl+z");
    assert_eq!(text(&mut app, "Notes"), "");
}

#[test]
fn an_undo_across_an_edit_the_editor_did_not_make_selects_what_it_brings_back() {
    let mut app = notes("one");
    app.click(Role::TextField, "Notes");
    app.press("End");
    app.press("Backspace");
    app.run(Note::Prepend("a".into()));
    app.press("Ctrl+z");
    app.press("Ctrl+z");
    assert_eq!(text(&mut app, "Notes"), "one");
    assert_eq!(selection(&mut app, "Notes"), Some([0, 2, 0, 3]));
}

#[test]
fn a_mark_put_after_the_cursor_by_the_app_leaves_it_on_a_characters_edge() {
    let mut app = notes("ab");
    app.click(Role::TextField, "Notes");
    app.press("Home");
    app.press("Right");
    app.run(Note::Insert(1, "\u{301}".into()));
    assert_eq!(node(&mut app, Role::TextField, "Notes").lines, ["a\u{301}b"]);
    assert_eq!(caret(&mut app, "Notes"), Some([0, 0]));
}

#[test]
fn a_composition_and_a_dead_key_reach_the_document() {
    let mut app = notes("");
    app.click(Role::TextField, "Notes");
    app.compose("に");
    assert_eq!(node(&mut app, Role::TextField, "Notes").lines, ["に"]);
    assert_eq!(text(&mut app, "Notes"), "");
    app.commit("日");
    assert_eq!(text(&mut app, "Notes"), "日");
    app.press_key(&Key::Other(0xfe51), 40);
    app.type_text("e");
    assert_eq!(text(&mut app, "Notes"), "日é");
}

#[test]
fn the_input_method_deletes_text_around_the_caret() {
    let mut app = notes("naïve");
    app.click(Role::TextField, "Notes");
    app.press("End");
    app.press("Left");
    app.delete_around("ïv".len(), 1);
    assert_eq!(text(&mut app, "Notes"), "na");
}

#[test]
fn copy_cut_paste_and_select_all_use_the_clipboard() {
    let mut app = notes("one two");
    app.click(Role::TextField, "Notes");
    app.press("Ctrl+a");
    app.press("Ctrl+c");
    assert_eq!(
        app.clipboard().and_then(|data| data.as_text().map(str::to_owned)).as_deref(),
        Some("one two")
    );
    app.press("Ctrl+x");
    assert_eq!(text(&mut app, "Notes"), "");
    app.set_clipboard(&ClipboardData::text("a\nb"));
    app.paste();
    assert_eq!(text(&mut app, "Notes"), "a\nb");
    assert_eq!(app.undo_label(), "Undo Paste");
}

#[test]
fn selecting_offers_the_primary_selection() {
    let mut app = notes("one two");
    app.set_middle_click_paste(true);
    app.click(Role::TextField, "Notes");
    app.press("Ctrl+a");
    assert_eq!(app.primary_selection().as_deref(), Some("one two"));
}

#[test]
fn the_reader_gets_the_text_the_cursor_and_the_selection() {
    let mut app = notes("one\ntwo");
    app.click(Role::TextField, "Notes");
    app.press("Ctrl+End");
    app.press("Shift+Left");
    let read = node(&mut app, Role::TextField, "Notes");
    assert_eq!(read.value, "one\ntwo");
    assert_eq!(read.lines, ["one", "two"]);
    assert_eq!(read.selection, Some([1, 3, 1, 2]));
    assert_eq!(read.caret, Some([1, 2]));
}

#[test]
fn a_read_only_editor_selects_and_copies_and_changes_nothing() {
    let mut app = notes("");
    app.click(Role::TextField, "Log");
    app.type_text("x");
    app.press("Delete");
    app.press("Ctrl+a");
    app.press("Ctrl+c");
    assert_eq!(text(&mut app, "Log"), "started\nready");
    let clipboard = app.clipboard().and_then(|data| data.as_text().map(str::to_owned));
    assert_eq!(clipboard.as_deref(), Some("started\nready"));
    let read = node(&mut app, Role::TextField, "Log");
    assert!(read.states.contains(&reading::tree::State::ReadOnly));
    assert_eq!(app.undo_label(), "Undo");
}

/// A text whose edits cannot run now, as in a log that an app follows.
struct Kept {
    text: TextDocument,
    read_only: bool,
}

impl Component for Kept {
    type Command = Note;

    fn view(&self) -> Element<Note> {
        text_editor(&self.text, Note::Edit)
            .accessible_name(Text::verbatim("Log"))
            .read_only(self.read_only)
            .into_element()
    }

    fn command_state(&self, _: &Note) -> CommandState {
        CommandState::unavailable(Text::verbatim("The file cannot be written."))
    }

    fn run(&mut self, _: Note, _: &mut Cx<Kept>) {}
}

#[test]
fn a_text_that_is_only_read_is_not_locked_with_its_edits() {
    let kept = |read_only| Kept { text: TextDocument::from("ready".to_owned()), read_only };
    let mut app = TestApp::showing(kept(true));
    let is_locked =
        |read: &reading::tree::Node| read.states.contains(&reading::tree::State::Disabled);
    assert!(!is_locked(&node(&mut app, Role::TextField, "Log")));
    app.click(Role::TextField, "Log");
    app.press("Ctrl+a");
    app.press("Ctrl+c");
    let clipboard = app.clipboard().and_then(|data| data.as_text().map(str::to_owned));
    assert_eq!(clipboard.as_deref(), Some("ready"));

    drop(app);
    let mut app = TestApp::showing(kept(false));
    let read = node(&mut app, Role::TextField, "Log");
    assert!(is_locked(&read));
}

/// A script, colored as a preview shows it.
struct Script(TextDocument);

impl Component for Script {
    type Command = Note;

    fn view(&self) -> Element<Note> {
        let colors = [
            (0..11, Token::Muted),
            (12..15, Token::Label(NamedColor::Blue)),
            (26..32, Token::Label(NamedColor::Green)),
        ];
        text_editor(&self.0, Note::Edit)
            .accessible_name(Text::verbatim("Script"))
            .read_only(true)
            .mono()
            .flat()
            .colored(colors)
            .into_element()
    }

    fn run(&mut self, _: Note, _: &mut Cx<Script>) {}
}

#[test]
fn the_parts_of_a_text_that_is_read_have_their_colors() {
    let script = "# the day's\nset -eu\ncp -n \"$day\"/* to";
    let mut app = TestApp::showing(Script(TextDocument::from(script.to_owned())));
    app.resize(240, 80);
    app.settle();
    app.snapshot("editor-colored");
}

/// A text that is only read, in a window that closes with Space.
struct Read(TextDocument);

impl Component for Read {
    type Command = Note;

    fn view(&self) -> Element<Note> {
        text_editor(&self.0, Note::Edit)
            .accessible_name(Text::verbatim("Page"))
            .read_only(true)
            .offer(Note::Close)
    }

    fn run(&mut self, command: Note, cx: &mut Cx<Read>) {
        if command == Note::Close {
            cx.close_window();
        }
    }
}

#[test]
fn a_letter_typed_in_a_text_that_is_only_read_is_the_windows() {
    let mut app = TestApp::showing(Read(TextDocument::from("one".to_owned())));
    app.click(Role::TextField, "Page");
    app.press("x");
    app.settle();
    assert_eq!(app.windows(), 1);
    app.press("Space");
    app.settle();
    assert_eq!(app.windows(), 0);
}

#[test]
fn what_the_app_finds_is_selected_and_the_persons_selection_stands_until_the_next() {
    let mut app = notes("");
    app.run(Note::Find(8..13));
    app.settle();
    assert_eq!(selection(&mut app, "Log"), Some([1, 0, 1, 5]));
    app.find(Role::TextField, "Log").perform(Action::Focus);
    app.press("Ctrl+Home");
    assert_eq!(selection(&mut app, "Log"), None);
    app.run(Note::Prepend("x".into()));
    app.settle();
    assert_eq!(selection(&mut app, "Log"), None, "nothing else was found");
    app.run(Note::Find(0..3));
    app.settle();
    assert_eq!(selection(&mut app, "Log"), Some([0, 0, 0, 3]));
}

#[test]
fn an_edit_the_app_refuses_leaves_the_text_and_the_cursor_as_the_document_has_them() {
    let mut app = notes("ab");
    app.click(Role::TextField, "Notes");
    app.press("End");
    app.type_text("#");
    assert_eq!(text(&mut app, "Notes"), "ab");
    assert_eq!(node(&mut app, Role::TextField, "Notes").lines, ["ab"]);
    assert_eq!(caret(&mut app, "Notes"), Some([0, 2]));
    app.type_text("c");
    assert_eq!(text(&mut app, "Notes"), "abc");
}

#[test]
fn the_reader_lands_on_blank_lines() {
    let mut app = notes("one\n\nthree\n");
    app.click(Role::TextField, "Notes");
    app.press("Ctrl+Home");
    app.press("Down");
    assert_eq!(node(&mut app, Role::TextField, "Notes").lines, ["one", "", "three", ""]);
    assert_eq!(caret(&mut app, "Notes"), Some([1, 0]));
    app.press("Ctrl+End");
    assert_eq!(caret(&mut app, "Notes"), Some([3, 0]));
}

#[test]
fn the_reader_has_the_cursor_after_a_composition_at_the_end_of_the_text() {
    let mut app = notes("ab");
    app.click(Role::TextField, "Notes");
    app.press("End");
    app.compose("に");
    assert_eq!(node(&mut app, Role::TextField, "Notes").lines, ["abに"]);
    assert_eq!(caret(&mut app, "Notes"), Some([0, 3]));
}

#[test]
fn the_reader_is_told_the_editor_holds_several_lines() {
    let mut app = notes("");
    let read = node(&mut app, Role::TextField, "Notes");
    assert!(read.states.contains(&reading::tree::State::Multiline), "{:?}", read.states);
}

#[test]
fn the_wheel_scrolls_the_text_and_leaves_the_cursor() {
    let numbered = (0..200).fold(String::new(), |mut text, line| {
        text.push_str(&format!("Line {line}\n"));
        text
    });
    let mut app = notes(&numbered);
    app.click(Role::TextField, "Notes");
    app.press("Ctrl+Home");
    let first = |app: &mut TestApp| node(app, Role::TextField, "Notes").lines[0].clone();
    assert_eq!(first(&mut app), "Line 0");
    app.scroll(Role::TextField, "Notes", Vector::new(0.0, 2_000.0));
    assert_ne!(first(&mut app), "Line 0");
    app.type_text("x");
    assert!(text(&mut app, "Notes").starts_with("xLine 0\n"));
    assert_eq!(first(&mut app), "xLine 0");
    app.scroll(Role::TextField, "Notes", Vector::new(0.0, 2_000.0));
    app.scroll(Role::TextField, "Notes", Vector::new(0.0, -4_000.0));
    assert_eq!(first(&mut app), "xLine 0");
}

/// The median time from a key to its frame in the notes of each of
/// `texts`, over `keys` typed at their end, which then end with them. A
/// thread runs one app at a time, so each app has a thread of its own, and
/// each key goes to one right after the other, so that whatever else the
/// machine runs slows both alike.
fn typing_medians(texts: [String; 2], keys: usize) -> [Duration; 2] {
    thread::scope(|scope| {
        let typists = texts.map(|text| {
            let (key, keys_in) = mpsc::channel::<()>();
            let (took, time) = mpsc::channel();
            scope.spawn(move || {
                let mut app = notes(&text);
                app.click(Role::TextField, "Notes");
                app.press("Ctrl+End");
                for () in keys_in {
                    let started = Instant::now();
                    app.type_text("x");
                    took.send(started.elapsed()).expect("the test waits for each key");
                }
                let lines = node(&mut app, Role::TextField, "Notes").lines;
                assert_eq!(lines.last().map(String::as_str), Some("x".repeat(keys).as_str()));
            });
            (key, time)
        });
        let mut times = [Vec::new(), Vec::new()];
        for _ in 0..keys {
            for ((key, time), times) in typists.iter().zip(&mut times) {
                key.send(()).expect("the app's thread runs");
                times.push(time.recv().expect("the app's thread runs"));
            }
        }
        times.map(|mut times| {
            times.sort();
            times[times.len() / 2]
        })
    })
}

/// Section 45.7's bar: a key in a 10 MB document costs what it costs in
/// a document as long as the view and a screen above and below it, as
/// the editor lays out and describes only those paragraphs. A build with
/// optimizations also holds it to the typing budget itself.
#[test]
fn typing_in_a_ten_megabyte_document_is_as_quick_as_in_a_short_one() {
    let line = "A line of the notes, with plain words that fill it out.\n";
    let texts = [200, 10 * 1024 * 1024 / line.len()].map(|lines| line.repeat(lines));
    let [short, long] = typing_medians(texts, 25);
    assert!(long <= short * 2 + Duration::from_millis(2), "{long:?} a key, against {short:?}");
    if !cfg!(debug_assertions) {
        assert!(long <= budget::TYPING_MEDIAN, "{long:?} a key");
    }
}

#[test]
fn a_read_only_editor_opens_no_input_method() {
    let mut app = notes("");
    app.click(Role::TextField, "Notes");
    assert!(app.told_text_input().is_some());
    app.click(Role::TextField, "Log");
    assert_eq!(app.told_text_input(), None);
}

#[test]
#[should_panic(expected = "no accessible name")]
fn an_editor_without_an_accessible_name_panics_in_a_debug_build() {
    struct Nameless;
    impl Component for Nameless {
        type Command = Note;
        fn view(&self) -> Element<Note> {
            text_editor(&TextDocument::new(), Note::Edit).into_element()
        }
        fn run(&mut self, _: Note, _: &mut Cx<Nameless>) {}
    }
    let mut app = TestApp::showing(Nameless);
    app.settle();
}
