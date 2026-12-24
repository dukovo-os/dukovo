// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window as a person uses it, with Notes in it.

use std::cell::Cell;

use dukui::image::Image;
use dukui::layout::Size;
use dukui::testing::{Role, TestApp};
use dukui_host::shown::Shown;
use dukui_host::wire::{Notice, Say, Tell};
use dukui_host::{Input, Room};
use dukui_platform::{Button, PointerKind, Scheme};

use super::FIRST_SIZE;
use super::command::PreviewCommand;
use super::stand::{PAST_TITLE, Script, app_with, open, test_of};
use super::viewing::View;
use crate::session::screen::tests::{Asked, Log, started};

/// What the picture of Notes is called.
const PICTURE: &str = "Notes, the app itself";

/// The window, what its session hears, and what its programs were asked.
struct Rig {
    app: TestApp,
    script: Script,
    log: Log,
}

impl Rig {
    /// One as large as it is at first, before anything was built.
    fn new(view: View) -> Rig {
        Rig::of_size(view, FIRST_SIZE)
    }

    fn of_size(view: View, size: Size) -> Rig {
        let log = Log::default();
        let (window, script) = open(log.clone());
        let held = Cell::new(Some(window));
        let open = move || held.take().expect("the app opens one window")();
        Rig { app: TestApp::new(app_with(view, size, open)), script, log }
    }

    /// One that shows the first preview of Notes, in the program 1.
    fn showing(view: View) -> Rig {
        let mut rig = Rig::new(view);
        rig.hears(Script::shows);
        rig.log.take();
        rig
    }

    /// The session hears what `says` has the script say.
    fn hears(&mut self, says: impl FnOnce(&Script)) {
        says(&self.script);
        self.app.settle();
    }

    /// What the programs were asked since this was last called.
    fn asked(&mut self) -> Vec<(u64, Asked)> {
        self.app.settle();
        self.log.take()
    }

    /// What the program `number` was told of the person since this was last
    /// called.
    fn inputs(&mut self, number: u64) -> Vec<Input> {
        let of = |(to, asked)| match asked {
            Asked::Told(Tell::Input(input)) if to == number => Some(input),
            _ => None,
        };
        self.asked().into_iter().filter_map(of).collect()
    }

    /// What the program `number` was last told to be shown with.
    fn shown_with(&mut self, number: u64) -> Option<Shown> {
        let of = |(to, asked)| match asked {
            Asked::Told(Tell::Shown(shown)) if to == number => Some(*shown),
            _ => None,
        };
        self.asked().into_iter().rev().find_map(of)
    }
}

#[test]
fn the_window_says_what_happens_until_the_first_picture() {
    const HINT: &str = "Press, type and scroll in it: it is the app itself";
    let mut rig = Rig::new(View::One);
    rig.app.expect(Role::Label, "Building the previews…");
    rig.app.expect_none(Role::Label, "0 previews");
    rig.hears(|script| {
        script.builds(&[]);
        script.lists(1, &["editor::empty", "library::one_note"]);
    });
    rig.app.expect(Role::Label, "Starting the app…");
    rig.app.expect(Role::Label, "2 previews");
    rig.app.expect_none(Role::Label, HINT);
    let title = rig.app.window(0).title();
    assert_eq!(title.replace(['\u{2068}', '\u{2069}'], ""), "notes: preview");
    assert_eq!(rig.app.find(Role::List, "Previews").items(), ["Empty", "One note"]);
    assert_eq!(rig.asked()[0], (1, started(&test_of("editor::empty"), true)));
    rig.hears(|script| script.paints(1));
    rig.app.expect(Role::Group, PICTURE);
    rig.app.expect_none(Role::Label, "Starting the app…");
    rig.app.expect(Role::Label, HINT);
}

#[test]
fn the_preview_chosen_in_the_list_is_the_one_that_shows() {
    let mut rig = Rig::showing(View::One);
    rig.app.click(Role::ListItem, "Long titles");
    let start = (2, started(&test_of("editor::long_titles"), true));
    assert!(rig.asked().contains(&start), "another program shows it");
    // As in every list, the arrows go on from there.
    rig.app.press("Down");
    assert!(rig.app.find(Role::ListItem, "Offline").is_selected());
    assert!(rig.asked().contains(&(3, started(&test_of("editor::offline"), true))));
}

#[test]
fn the_list_has_only_what_the_person_looks_for() {
    let mut rig = Rig::showing(View::One);
    rig.app.click(Role::SearchField, "Find a preview");
    rig.app.type_text("note");
    let rows = rig.app.find(Role::List, "Previews").items();
    assert_eq!(rows, ["One note", "A thousand notes"]);
    assert_eq!(rig.asked(), [], "what shows is not another");
    rig.app.type_text("book");
    rig.app.expect(Role::Label, "No preview has this name.");
}

#[test]
fn what_is_pressed_in_the_picture_is_pressed_in_the_app_at_its_own_pixels() {
    let mut rig = Rig::new(View::One);
    rig.hears(Script::shows);
    let room = rig.inputs(1).into_iter().rev().find_map(|input| match input {
        Input::Room(room) => Some(room),
        _ => None,
    });
    let room = room.expect("it is told of its room");
    rig.app.click(Role::Group, PICTURE);
    let inputs = rig.inputs(1);
    let buttons: Vec<_> = inputs
        .into_iter()
        .filter_map(|input| match input {
            Input::Pointer { kind: PointerKind::Button { button, pressed }, x, y, .. } => {
                Some((button, pressed, x.round(), y.round()))
            }
            _ => None,
        })
        .collect();
    let middle = |side: u32| (f64::from(side) / 2.0).round();
    let of = |pressed| (Button::Primary, pressed, middle(room.width), middle(room.height));
    assert_eq!(buttons, [of(true), of(false)]);
}

#[test]
fn the_keyboard_is_the_apps_once_the_person_is_in_it_and_escape_twice_leaves() {
    /// The keys that went down, by what they type, or none for the others.
    fn typed(inputs: &[Input]) -> Vec<Option<&str>> {
        let of = |input| match input {
            &Input::Key(ref key) if key.pressed => Some(key.text.as_deref()),
            _ => None,
        };
        inputs.iter().filter_map(of).collect()
    }
    let mut rig = Rig::showing(View::One);
    rig.app.press("F9");
    assert_eq!(typed(&rig.inputs(1)), [], "the window's own list goes and comes");
    rig.app.press("F9");

    rig.app.click(Role::Group, PICTURE);
    rig.app.expect(Role::Label, "Escape twice leaves the app");
    rig.log.take();
    rig.app.press("n");
    rig.app.press("Ctrl+S");
    rig.app.press("Tab");
    rig.app.press("Escape");
    let inputs = rig.inputs(1);
    assert_eq!(typed(&inputs), [Some("n"), None, None, None], "all but its own keys: {inputs:?}");
    assert!(rig.app.find(Role::Group, PICTURE).has_focus());

    rig.app.press("Escape");
    rig.app.press("Escape");
    assert!(!rig.app.find(Role::Group, PICTURE).has_focus());
    assert!(rig.inputs(1).contains(&Input::Focus(false)));
}

#[test]
fn what_it_is_shown_with_is_told_to_the_app_and_goes_back_at_once() {
    let mut rig = Rig::showing(View::One);
    rig.app.click(Role::ComboBox, "Theme");
    rig.app.click(Role::ListItem, "Light");
    let shown = rig.shown_with(1).expect("the same program shows it");
    assert_eq!((shown.scheme, shown.text), (Scheme::Light, 100));
    rig.app.click(Role::ComboBox, "Text");
    rig.app.click(Role::ListItem, "200%");
    assert_eq!(rig.shown_with(1).map(|shown| shown.text), Some(200));
    rig.app.expect(Role::Label, "2 changed");

    rig.app.click(Role::Link, "Back to usual");
    let shown = rig.shown_with(1).expect("it is told of that too");
    assert_eq!((shown.scheme, shown.text), (Scheme::Dark, 100));
    rig.app.expect(Role::Label, "None changed");
}

#[test]
fn a_variant_that_is_opened_shows_alive() {
    let mut rig = Rig::showing(View::All);
    rig.hears(|script| script.sees(1));
    rig.app.expect(Role::Label, "9 variants, 1 to look at");
    rig.app.double_click(Role::GridCell, "High contrast");
    rig.app.expect(Role::Group, PICTURE);
    assert_eq!(rig.shown_with(1).map(|shown: Shown| shown.scheme), Some(Scheme::HighContrast));
    rig.app.expect(Role::Label, "1 changed");
}

#[test]
fn the_last_picture_stays_while_the_code_does_not_build() {
    let mut rig = Rig::showing(View::One);
    rig.hears(Script::fails);
    rig.app.expect(Role::Group, PICTURE);
    rig.app.find_containing(Role::Alert, "1 error in src/editor.rs, line 52.");
    rig.app.expect(Role::Label, "src/editor.rs does not build.");
    rig.hears(|script| script.builds(&["src/editor.rs"]));
    rig.app.expect_none(Role::Label, "src/editor.rs does not build.");
}

#[test]
fn the_answer_to_a_question_is_the_apps_alone() {
    let mut rig = Rig::showing(View::One);
    let permission = || "location".to_owned();
    let asks = |script: &Script| {
        script.says(1, Say::Asks { question: 7, permission: permission(), reason: String::new() });
    };
    rig.hears(asks);
    rig.app.expect(Role::Label, "Allow notes to know where this computer is?");
    rig.app.click(Role::Button, "Allow once");
    let answer = Tell::Answer { question: 7, allow: true, once: true };
    assert!(rig.asked().contains(&(1, Asked::Told(answer))));
    rig.app.expect_none(Role::Button, "Allow once");
    rig.hears(asks);
    rig.app.click(Role::Button, "Don't allow");
    let answer = Tell::Answer { question: 7, allow: false, once: false };
    assert!(rig.asked().contains(&(1, Asked::Told(answer))));
}

#[test]
fn a_notification_is_pressed_as_on_its_place_on_dukovo() {
    let mut rig = Rig::showing(View::One);
    let notice = Notice {
        id: "kept".into(),
        title: "Kept on this computer".into(),
        body: String::new(),
        buttons: vec!["Open".into(), "Show the note".into()],
    };
    rig.hears(|script| script.says(1, Say::Notice(notice)));
    rig.app.click(Role::Button, "Show the note");
    let pressed = Tell::Pressed { id: "kept".into(), button: Some(1) };
    assert!(rig.asked().contains(&(1, Asked::Told(pressed))));
    rig.app.expect_none(Role::Label, "Kept on this computer");
}

#[test]
fn all_of_the_picture_shows_until_the_person_wants_it_larger() {
    let mut rig = Rig::showing(View::One);
    let sizes = |rig: &mut Rig| {
        let [_, _, width, height] = rig.app.find(Role::Group, PICTURE).place().expect("it shows");
        (width, height)
    };
    let whole = sizes(&mut rig);
    rig.app.press("Ctrl+0");
    let real = sizes(&mut rig);
    // The window of 760 by 480, with some desktop at each side.
    assert_eq!(real.0, 816);
    rig.app.press("Ctrl+=");
    assert!(sizes(&mut rig).0 > real.0);
    for _ in 0..4 {
        rig.app.press("Ctrl+-");
    }
    assert_eq!(sizes(&mut rig), whole, "smaller than that would show nothing more");
}

#[test]
fn a_window_beside_an_editor_has_its_lists_above_the_picture() {
    let mut rig = Rig::of_size(View::One, Size::new(418.0, 690.0));
    rig.hears(Script::shows);
    rig.app.expect_none(Role::List, "Previews");
    rig.app.click(Role::ComboBox, "Previews");
    rig.app.click(Role::ListItem, "Settings");
    assert!(rig.asked().contains(&(2, started(&test_of("settings::settings"), true))));
    rig.app.click(Role::ToggleButton, "What it is shown with");
    rig.app.expect(Role::ComboBox, "Theme");
}

#[test]
fn the_picture_is_copied_as_the_app_painted_it() {
    let mut rig = Rig::showing(View::One);
    rig.app.press("Ctrl+C");
    let copied = rig.app.clipboard().expect("something was copied");
    let picture =
        Image::decode_within(copied.as_image().expect("it is a picture"), 9_999, 9_999).unwrap();
    assert!(picture.width() >= 760 && picture.height() >= 480);
}

#[test]
fn the_screen_readers_words_stand_beside_the_place_that_made_them() {
    let mut rig = Rig::showing(View::One);
    rig.app.press("Ctrl+3");
    assert!(rig.inputs(1).contains(&Input::Read(true)), "it is asked what it holds");
    rig.hears(|script| script.reads(1));
    rig.app.expect(Role::Label, "What the screen reader says, in order");
    rig.app.expect(Role::ListItem, "button without a name");
    rig.app.press("Ctrl+1");
    assert!(rig.inputs(1).contains(&Input::Read(false)), "it costs the app nothing any more");
}

#[test]
fn the_app_as_it_was_has_a_window_of_its_own_until_the_person_closes_it() {
    let mut rig = Rig::showing(View::One);
    rig.hears(|script| script.goes_back(1, 2));
    assert_eq!(rig.app.windows(), 2);
    assert_eq!(rig.app.window(1).title(), PAST_TITLE);
    let asked = rig.asked();
    let room = Input::Room(Room { width: 760, height: 480, scale: 1.0 });
    assert!(asked.contains(&(2, Asked::Told(Tell::Input(room)))), "{asked:?}");
    assert!(asked.contains(&(2, Asked::Told(Tell::Painted))), "{asked:?}");

    rig.app.window(1).close();
    assert_eq!(rig.app.windows(), 1);
    assert!(rig.asked().contains(&(2, Asked::Told(Tell::End))));
}

#[test]
fn the_app_as_it_was_goes_with_the_app() {
    let mut rig = Rig::showing(View::One);
    rig.hears(|script| script.goes_back(1, 2));
    assert_eq!(rig.app.windows(), 2);
    rig.hears(|script| script.says(1, Say::PastEnd));
    assert_eq!(rig.app.windows(), 1);
    // The next one opens a window again.
    rig.hears(|script| script.goes_back(1, 3));
    assert_eq!(rig.app.windows(), 2);
}

#[test]
fn the_picture_goes_into_the_file_that_the_person_names() {
    let mut rig = Rig::showing(View::One);
    let folder = rig.app.test_folder();
    let file = folder.path().join("empty.png");
    rig.app.press("Ctrl+S");
    rig.app.answer_file_chooser([&file]);
    rig.app.settle();
    let picture = Image::decode_within(&std::fs::read(&file).unwrap(), 9_999, 9_999).unwrap();
    assert!(picture.width() >= 760);
    assert_eq!(rig.app.note().map(|note| note.text), Some("empty.png was written.".into()));
}

#[test]
fn what_cannot_be_done_now_says_why() {
    let mut rig = Rig::new(View::One);
    rig.app.settle();
    let save = rig.app.find(Role::Button, "Save the picture…");
    assert!(!save.is_enabled());
    assert_eq!(save.reason(), "There is no picture yet.");
    rig.hears(Script::shows);
    assert!(rig.app.find(Role::Button, "Save the picture…").is_enabled());
}

#[test]
fn what_the_app_printed_is_shown_until_the_person_closes_it() {
    let mut rig = Rig::showing(View::One);
    rig.app.run(PreviewCommand::ShowPrinted);
    rig.app.expect(Role::Label, "loaded 3 notes");
    rig.app.press("Escape");
    rig.app.expect_none(Role::Label, "loaded 3 notes");
}

#[test]
fn the_window_closes_when_dukovo_ends_and_with_it_the_app_as_it_was() {
    let mut rig = Rig::showing(View::One);
    rig.hears(|script| script.goes_back(1, 2));
    assert_eq!(rig.app.windows(), 2);
    rig.asked();
    rig.hears(Script::ends);
    assert!(!rig.app.is_running());
    let asked = rig.log.take();
    assert!([1, 2].iter().all(|&one| asked.contains(&(one, Asked::Dropped))), "{asked:?}");
}
