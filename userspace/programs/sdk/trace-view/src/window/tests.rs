// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window as a person uses it, with the trace of the notes in it.

use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};

use dukui::prelude::*;
use dukui::testing::{Role, TestApp};
use dukui::widget::Direction;
use trace_model::sample;
use trace_model::window::Told;

use super::stand::Files;
use super::viewing::{View, Viewing};
use super::{FIRST_SIZE, ID, Link, Window, lanes, with_window};

/// The window, its files, and the `dukovo trace` that started it.
struct Rig {
    app: TestApp,
    files: Files,
    /// How often the window asked for the app to be traced again.
    asked: Arc<Mutex<u32>>,
    dukovo: Option<Sender<Told>>,
}

impl Rig {
    /// The window with the trace of `bytes`, as it is at first.
    fn new(bytes: &[u8]) -> Rig {
        Rig::with(bytes, View::Flame, FIRST_SIZE)
    }

    /// The same, as large as `size` and with `view` below the lanes.
    fn with(bytes: &[u8], view: View, size: Size) -> Rig {
        let files = Files::with(bytes);
        let asked = Arc::new(Mutex::new(0));
        let (dukovo, told) = channel();
        let counted = Arc::clone(&asked);
        let asks = move |_| {
            *counted.lock().unwrap() += 1;
            Ok(())
        };
        let link = Link::new(asks, told);
        let opening = files.opening();
        let open = move || Window::new(&opening, Some(link.clone()));
        let app = App::new(ID).model(Viewing { view, ..Viewing::default() });
        let mut app = TestApp::new(with_window(app, size, open));
        app.settle();
        Rig { app, files, asked, dukovo: Some(dukovo) }
    }

    fn notes() -> Rig {
        Rig::new(&sample::bytes())
    }

    /// Where the moment `ms` is in the lane whose name begins with `lane`,
    /// while what the window begins with shows: 300 ms from 2 s on.
    fn at(&mut self, lane: &str, ms: f64) -> (f64, f64) {
        let row = self.app.find_containing(Role::ListItem, lane);
        let [left, top, width, height] = row.place().expect("the lane shows").map(f64::from);
        let bars = width - lanes::NAMES;
        (left + lanes::NAMES + (ms - 2_000.0) / 300.0 * bars, top + height / 2.0)
    }

    /// Presses what was at `ms` in `lane`.
    fn press_at(&mut self, lane: &str, ms: f64) {
        let at = self.at(lane, ms);
        self.app.drag_by(at, Vector::new(0.0, 0.0));
    }

    /// Presses the name of the lane whose name begins with `lane`.
    fn press_name(&mut self, lane: &str) {
        let row = self.app.find_containing(Role::ListItem, lane);
        let [left, top, ..] = row.place().expect("the lane shows").map(f64::from);
        self.app.drag_by((left + 20.0, top + 10.0), Vector::new(0.0, 0.0));
    }

    /// The names of the lanes, from the top.
    fn lanes(&mut self) -> Vec<String> {
        let all = self.app.find(Role::Group, "What the app did").items();
        all.into_iter().map(|lane| lane.split(',').next().unwrap_or_default().to_owned()).collect()
    }

    /// Whether the panel or a bar says `words`.
    fn says(&mut self, words: &str) {
        self.app.expect(Role::Label, words);
    }
}

#[test]
fn the_window_begins_at_the_first_late_frame_and_says_what_made_it_late() {
    let mut rig = Rig::notes();
    rig.app.find_containing(Role::Window, "Notes: trace of ");
    rig.says("Chosen: 31 ms, one frame");
    rig.says("Two frames were lost here");
    rig.says("read notes.db");
    rig.says("19.2 ms of this frame");
    rig.says("2 × file.read, 401.4 kB");
    rig.app.expect(Role::Link, "src/library.rs:131");
    rig.app.find_containing(Role::Label, "A file was read in “run”, which holds up the window.");
    rig.app.expect(Role::Link, "Tasks, in the guide");
    rig.says("373 frames, 1 late.");
    rig.says("8,214 calls, none lost");
    rig.says("The app ran 6 percent slower for being watched");
}

#[test]
fn a_press_on_a_bar_tells_of_it_and_one_beside_all_of_nothing() {
    let mut rig = Rig::notes();
    rig.press_at("Files", 2_137.0);
    rig.says("file.read");
    rig.says("217.1 kB");
    rig.app.expect(Role::Link, "src/store.rs:44");
    // It lies in the chosen frame, which stays.
    rig.says("Chosen: 31 ms, one frame");
    rig.press_at("Files", 2_180.0);
    rig.says("Choose something in a lane, and what it was is here.");
    rig.app.find_containing(Role::Label, "Shown: 300 ms, ");
}

#[test]
fn a_drag_chooses_the_stretch_it_goes_over() {
    let mut rig = Rig::notes();
    let from = rig.at("Files", 2_010.0);
    let to = rig.at("Files", 2_060.0);
    rig.app.drag_by(from, Vector::new(to.0 - from.0, 0.0));
    rig.app.find_containing(Role::Label, "Chosen: 50 ms, 3 frames");
}

#[test]
fn the_wheel_shows_a_shorter_stretch_and_show_all_the_whole() {
    let mut rig = Rig::notes();
    rig.press_at("Files", 2_180.0);
    rig.app.scroll(Role::Group, "What the app did", Vector::new(0.0, -120.0));
    let shorter = rig.app.find_containing(Role::Label, "Shown: ").text();
    assert_eq!(shorter, "Shown: 150 ms, 8 frames");
    rig.app.press("Ctrl+0");
    rig.app.find_containing(Role::Label, "s, 373 frames");
}

#[test]
fn the_keyboard_reaches_every_thing_and_the_reader_says_what_it_comes_to() {
    let mut rig = Rig::notes();
    assert!(rig.app.find(Role::Group, "What the app did").has_focus());
    rig.app.press("Down Down Down");
    assert!(rig.app.find_containing(Role::ListItem, "Files, ").is_selected());
    rig.app.announcements();
    rig.app.press("Right");
    let said = rig.app.announcements().pop().expect("the reader says it").text;
    assert!(said.starts_with("file.read, /users/alex/app-data/notes-dev/notes.db, "), "{said}");
    assert_eq!(rig.app.find(Role::Group, "What the app did").value(), said);
    rig.app.press("End Right");
    let said = rig.app.announcements().pop().expect("the reader says it").text;
    assert_eq!(said, "Nothing more there");
}

#[test]
fn the_flame_graph_is_gone_through_with_the_arrows() {
    let mut rig = Rig::notes();
    rig.app.press("Tab Tab");
    assert!(rig.app.find(Role::Group, "Flame graph").has_focus());
    rig.app.press("Down");
    rig.says("file.read");
    rig.says("217.1 kB");
    rig.app.press("Right");
    rig.says("184.3 kB");
    rig.app.press("Up Up");
    rig.says("Library: Sort");
}

#[test]
fn the_table_says_what_the_picture_shows_and_what_is_chosen_there_is_in_both() {
    let mut rig = Rig::notes();
    rig.app.press("Ctrl+2");
    rig.app.settle();
    let table = rig.app.find_containing(Role::Row, "read notes.db");
    assert!(table.is_selected());
    rig.app.click(Role::Cell, "layout");
    rig.says("6.8 ms of this frame");
    rig.app.press("Ctrl+1");
    rig.app.expect(Role::Group, "Flame graph");
    rig.says("6.8 ms of this frame");
}

#[test]
fn a_press_on_a_column_lists_the_rows_in_its_order() {
    let mut rig = Rig::with(&sample::bytes(), View::Table, FIRST_SIZE);
    let is_above = |rig: &mut Rig, one: &str, other: &str| {
        let mut top = |of: &str| rig.app.find(Role::Cell, of).place().expect("it shows")[1];
        top(one) < top(other)
    };
    assert!(is_above(&mut rig, "draw", "picture"), "what took the longest is first");
    rig.app.click(Role::ColumnHeader, "At");
    rig.app.settle();
    assert!(is_above(&mut rig, "picture", "draw"), "it was before it");
}

#[test]
fn only_what_is_looked_for_shows_until_all_is_asked_for() {
    let mut rig = Rig::notes();
    rig.app.click(Role::SearchField, "Find a call or a file");
    rig.app.type_text("docd");
    rig.app.settle();
    rig.says("Only what you look for shows");
    rig.app.expect(Role::ListItem, "Services, docd, notifyd, 2 things");
    rig.app.expect(Role::ListItem, "Files, read, nothing in it");
    rig.says("Nothing of what you look for is in this time.");
    rig.app.press("Ctrl+0");
    rig.app.settle();
    rig.app.expect(Role::ListItem, "Services, docd, notifyd, 3 things");
    rig.app.expect_none(Role::Label, "Only what you look for shows");
}

#[test]
fn only_late_frames_leaves_what_was_done_in_their_time() {
    let mut rig = Rig::notes();
    rig.app.click(Role::ToggleButton, "Only late frames");
    rig.app.settle();
    rig.app.expect(Role::ListItem, "Frames, 60 a second, 1 thing");
    rig.app.expect(Role::ListItem, "Files, read, 2 things");
}

#[test]
fn calls_like_the_chosen_one_are_left_out_or_show_alone() {
    let mut rig = Rig::notes();
    rig.press_at("Files", 2_137.0);
    rig.app.press("Shift+F10");
    rig.app.click(Role::MenuItem, "Leave out calls like this");
    rig.app.settle();
    rig.app.expect(Role::ListItem, "Files, read, nothing in it");
    rig.app.press("Ctrl+0");
    rig.app.settle();
    rig.press_name("Services");
    rig.app.press("Home Shift+F10");
    rig.app.click(Role::MenuItem, "Only calls like this");
    rig.app.settle();
    rig.app.expect(Role::ListItem, "Files, read, nothing in it");
    rig.app.expect(Role::ListItem, "Services, docd, notifyd, 3 things");
}

#[test]
fn lanes_are_hidden_moved_and_shown_as_built_again() {
    const BUILT: [&str; 8] =
        ["Commands", "Frames", "UI thread", "Drawing", "Files", "Services", "Network", "sync"];
    let mut rig = Rig::notes();
    assert_eq!(rig.lanes(), BUILT);
    rig.press_name("Drawing");
    rig.app.press("Shift+F10");
    rig.app.click(Role::MenuItem, "Hide this lane");
    assert!(!rig.lanes().contains(&"Drawing".to_owned()));
    // The keyboard is in the lane below it, which goes up.
    rig.app.press("Alt+Up");
    assert_eq!(rig.lanes()[1..4], ["Frames", "Files", "UI thread"]);
    rig.app.click(Role::PopupButton, "Lanes");
    rig.app.click(Role::CheckMenuItem, "Threads");
    assert_eq!(rig.lanes(), ["Commands", "Frames", "Files", "Services", "Network"]);
    rig.press_name("Files");
    rig.app.press("Shift+F10");
    rig.app.click(Role::MenuItem, "Lanes as built");
    assert_eq!(rig.lanes(), BUILT);
}

#[test]
fn what_cannot_be_done_now_says_why() {
    let mut rig = Rig::new(&sample::data());
    rig.app.click(Role::PopupButton, "Lanes");
    let reason = |rig: &mut Rig, role, item: &str| rig.app.find(role, item).reason();
    let check = Role::CheckMenuItem;
    assert_eq!(reason(&mut rig, check, "Frames"), "This trace has none.");
    assert_eq!(reason(&mut rig, Role::MenuItem, "Show all"), "All of it shows.");
    rig.app.press("Escape");
    assert_eq!(reason(&mut rig, Role::ToggleButton, "Only late frames"), "No frame was late.");
}

#[test]
fn the_trace_is_saved_as_it_is_and_written_for_perfetto() {
    let mut rig = Rig::notes();
    let saved = rig.files.path().join("kept.dktrace");
    rig.app.press("Ctrl+S");
    rig.app.answer_file_chooser([&saved]);
    rig.app.settle();
    assert!(std::fs::read(&saved).unwrap() == sample::bytes());
    assert_eq!(rig.app.note().map(|note| note.text), Some("kept.dktrace is written.".into()));

    let exported = rig.files.path().join("kept.json");
    rig.app.click(Role::PopupButton, "File");
    rig.app.click(Role::MenuItem, "Export for Perfetto…");
    rig.app.answer_file_chooser([&exported]);
    rig.app.settle();
    assert!(std::fs::read(&exported).unwrap().starts_with(b"{"));
}

#[test]
fn another_trace_is_opened_from_its_file_and_one_that_is_none_leaves_the_first() {
    let mut rig = Rig::notes();
    let other = rig.files.write("other.dktrace", &sample::data());
    rig.app.press("Ctrl+O");
    rig.app.answer_file_chooser([&other]);
    rig.app.settle();
    rig.says("2 calls, none lost");
    // Its code is elsewhere.
    rig.app.press("End");
    let menu = |rig: &mut Rig, item: &str| rig.app.find(Role::MenuItem, item).reason();
    rig.app.press("Shift+F10");
    let why = menu(&mut rig, "Show its line in the editor");
    assert_eq!(why, "The app's code is not at hand for a trace from a file.");
    rig.app.press("Escape");

    let none = rig.files.write("notes.txt", b"# Notes\n");
    rig.app.press("Ctrl+O");
    rig.app.answer_file_chooser([&none]);
    rig.app.settle();
    rig.says("2 calls, none lost");
    let note = rig.app.note().expect("it says why").text;
    assert!(note.starts_with("notes.txt: "), "{note}");
}

#[test]
fn the_app_is_traced_again_and_its_new_trace_shows() {
    let mut rig = Rig::notes();
    let second = rig.files.write("second.dktrace", &sample::data());
    rig.app.press("F5");
    rig.app.find_containing(Role::Status, "Notes runs and is traced.");
    rig.dukovo.as_ref().unwrap().send(Told::Traced(second)).unwrap();
    rig.app.settle();
    assert_eq!(*rig.asked.lock().unwrap(), 1);
    rig.says("2 calls, none lost");
    rig.app.expect_none(Role::Status, "Notes runs and is traced.");
}

#[test]
fn an_app_that_was_not_traced_again_says_why_and_can_be_once_more() {
    let mut rig = Rig::notes();
    let dukovo = rig.dukovo.take().unwrap();
    rig.app.press("F5");
    dukovo.send(Told::Failed("it does not build".into())).unwrap();
    rig.app.settle();
    rig.app.find_containing(Role::Alert, "It was not traced again: it does not build");
    rig.says("373 frames, 1 late.");
    // `dukovo` ends, which this window learns as it asks.
    drop(dukovo);
    rig.app.press("F5");
    rig.app.settle();
    rig.app.find_containing(Role::Alert, "“dukovo trace” has ended.");
}

#[test]
fn an_app_that_ended_before_its_window_says_that_nothing_was_traced() {
    let mut rig = Rig::new(&sample::nothing());
    rig.app.expect(Role::Heading, "Nothing was traced");
    rig.says("The app ended before its window.");
    rig.app.expect(Role::Button, "Trace again");
}

#[test]
fn a_file_that_is_no_trace_says_so() {
    let mut rig = Rig::new(b"# Notes\n");
    rig.app.expect(Role::Heading, "This is no trace that can be shown");
    rig.app.expect(Role::Button, "Open a trace…");
}

#[test]
fn what_is_known_of_a_call_is_copied_in_lines() {
    let mut rig = Rig::notes();
    rig.press_at("Files", 2_137.0);
    rig.app.press("Ctrl+C");
    let copied = rig.app.clipboard().expect("something was copied");
    let lines = "file.read\nat 2.133200 s\nto /users/alex/app-data/notes-dev/notes.db\n217088 bytes\n\
                 waited 0.002600 s\ntook 0.010900 s\nfrom src/store.rs:44\n";
    assert_eq!(copied.as_text(), Some(lines));
}

#[test]
fn a_narrow_window_has_the_panel_as_a_third_view() {
    let mut rig = Rig::with(&sample::bytes(), View::Flame, Size::new(400.0, 690.0));
    rig.app.expect_none(Role::Label, "19.2 ms of this frame");
    rig.app.click(Role::RadioButton, "Details");
    rig.says("19.2 ms of this frame");
    // Beside the lanes it is there without that.
    rig.app.resize(1_200, 690);
    rig.says("19.2 ms of this frame");
    rig.app.expect(Role::Group, "Flame graph");
}

#[test]
fn time_runs_from_left_to_right_where_lines_run_to_the_left() {
    let mut rig = Rig::notes();
    rig.app.set_direction(Direction::RightToLeft);
    rig.app.resize(1_230, 690);
    let row = rig.app.find_containing(Role::ListItem, "Files, ");
    let [left, top, width, height] = row.place().expect("the lane shows").map(f64::from);
    let x = left + 137.0 / 300.0 * (width - lanes::NAMES);
    rig.app.drag_by((x, top + height / 2.0), Vector::new(0.0, 0.0));
    rig.says("217.1 kB");
}

#[test]
fn everything_can_be_reached_and_is_named() {
    for view in [View::Flame, View::Table, View::Details] {
        for size in [FIRST_SIZE, Size::new(400.0, 690.0)] {
            Rig::with(&sample::bytes(), view, size).app.check_accessibility();
        }
    }
    Rig::new(&sample::data()).app.check_accessibility();
    Rig::new(&sample::nothing()).app.check_accessibility();
    Rig::new(b"").app.check_accessibility();
}
