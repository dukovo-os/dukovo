// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The windows of an app with documents: what becomes of the person's work
//! whatever they, other programs and the disk do.

use std::time::Duration;

use dukui_pdf::read::Pdf;

use super::open::first_words;
use super::tests_letter::{Cmd, Letter, all, app, button, opened_with, press, says, titles, write};
use super::window::as_name;
use crate::access::{Action, Role};
use crate::controls::command_bar_of;
use crate::file::service::stand_in::StandIn;
use crate::menu::{self, item};
use crate::testing::{DialogKind, Ending, TestApp, TestFile};
use crate::{
    App, Component, Cx, Doc, DocState, Element, IntoElement, SetsValue, StartPage, Text, col,
    menu_bar, text, text_field,
};

/// Past the pause after which a change is written.
const PAUSE: Duration = Duration::from_secs(3);

#[test]
fn an_app_starts_with_a_new_document_that_leaves_nothing_behind() {
    let mut app = TestApp::new(app());
    assert_eq!(titles(&mut app), ["Untitled"]);
    let mut window = app.window(0);
    assert!(!window.is_edited());
    assert_eq!(window.doc_state(), DocState::Saved);
    window.close();
    assert_eq!(app.windows(), 0, "nothing is asked of what is empty");
    let mut app = app.restarted(Ending::Quit, self::app());
    assert_eq!(titles(&mut app), ["Untitled"]);
}

#[test]
fn a_file_the_app_is_opened_with_takes_the_place_of_a_new_document() {
    let mut app = TestApp::new(app());
    assert_eq!(titles(&mut app), ["Untitled"]);
    let _trip = app.open_document("Trip.letter", "Dear lake");
    assert_eq!(titles(&mut app), ["Trip.letter"]);
    assert_eq!(app.window(0).document_bytes(), b"Dear lake");
    let _more = app.open_document("More.letter", "Dear ferry");
    assert_eq!(titles(&mut app), ["Trip.letter", "More.letter"]);
    assert_eq!(app.recent_documents(), ["More.letter", "Trip.letter"]);
}

#[test]
fn a_title_shows_a_box_for_a_letter_that_turns_text_around() {
    let mut app = TestApp::new(app());
    let _file = app.open_document("Trip\u{202e}gpj.letter", "Dear lake");
    assert_eq!(titles(&mut app), ["Trip\u{25a1}gpj.letter"]);
    assert_eq!(app.recent_documents(), ["Trip\u{202e}gpj.letter"]);
}

#[test]
fn a_file_that_a_window_shows_opens_no_other() {
    let mut app = TestApp::new(app());
    let trip = app.open_document("Trip.letter", "Dear lake");
    write(&mut app, "Hello");
    app.open_files([&trip]);
    app.settle();
    assert_eq!(app.windows(), 1);
    assert_eq!(app.window(0).document_bytes(), b"Dear lakeHello");
}

#[test]
fn a_change_is_written_by_itself_and_undo_takes_it_back() {
    let mut app = TestApp::new(app());
    let trip = app.open_document("Trip.letter", "Dear lake");
    write(&mut app, "!");
    assert_eq!(app.window(0).doc_state(), DocState::Edited);
    assert!(app.window(0).is_edited());
    assert_eq!(trip.bytes(), b"Dear lake", "it waits for a pause");
    app.advance(PAUSE);
    assert_eq!(trip.bytes(), b"Dear lake!");
    assert_eq!(app.window(0).doc_state(), DocState::Saved);
    assert!(!app.window(0).is_edited());
    press(&mut app, "Ctrl+Z");
    assert_eq!(app.window(0).document_bytes(), b"Dear lake");
    app.advance(PAUSE);
    assert_eq!(trip.bytes(), b"Dear lake");
    press(&mut app, "Ctrl+Shift+Z");
    assert_eq!(app.window(0).document_bytes(), b"Dear lake!");
    app.advance(PAUSE);
    assert_eq!(trip.bytes(), b"Dear lake!");
}

#[test]
fn what_has_no_name_is_kept_and_comes_back_after_a_crash_with_a_word() {
    let mut app = TestApp::new(app());
    write(&mut app, "Dogs, bicycles");
    app.advance(PAUSE);
    let mut app = app.restarted(Ending::Crash, self::app());
    assert_eq!(titles(&mut app), ["Untitled"]);
    assert_eq!(app.window(0).document_bytes(), b"Dogs, bicycles");
    assert!(app.window(0).is_edited(), "no file has it");
    says(&mut app, "Brought back after the app stopped at ");
    let mut app = app.restarted(Ending::SignOut, self::app());
    assert_eq!(app.window(0).document_bytes(), b"Dogs, bicycles");
    assert!(!all(&mut app).contains("Brought back"), "that was no crash");
}

#[test]
fn quitting_asks_nothing_and_what_no_file_has_comes_back() {
    let mut app = TestApp::new(app());
    write(&mut app, "Dogs");
    let mut app = app.restarted(Ending::Quit, self::app());
    assert_eq!(titles(&mut app), ["Untitled"]);
    assert_eq!(app.window(0).document_bytes(), b"Dogs");
}

#[test]
fn closing_what_has_no_name_asks_and_deletes_it_only_when_told() {
    let mut app = TestApp::new(app());
    write(&mut app, "Dogs and cats");
    app.window(0).close();
    app.expect(Role::AlertDialog, "Keep this before you close it?");
    says(&mut app, "It has 3 words and no name yet.");
    button(&mut app, "Back");
    app.expect_none(Role::AlertDialog, "Keep this before you close it?");
    assert_eq!(app.window(0).document_bytes(), b"Dogs and cats");
    app.window(0).close();
    button(&mut app, "Delete it");
    assert_eq!(app.windows(), 0);
    let mut app = app.restarted(Ending::Quit, self::app());
    assert_eq!(app.window(0).document_bytes(), b"", "nothing is left of it");
}

#[test]
fn closing_what_has_no_name_can_save_it_where_the_person_says() {
    let mut app = TestApp::new(app());
    let folder = app.test_folder();
    write(&mut app, "Dogs");
    app.window(0).close();
    button(&mut app, "Save…");
    app.answer_file_chooser([folder.path().join("Pets.letter")]);
    app.settle();
    assert_eq!(app.windows(), 0);
    let pets = std::fs::read(folder.path().join("Pets.letter")).unwrap();
    assert_eq!(pets, b"Dogs");
    assert_eq!(app.recent_documents(), ["Pets.letter"]);
}

#[test]
fn a_document_saved_by_hand_asks_before_it_closes_over_changes() {
    let mut app = TestApp::new(app());
    let script = app.open_document("backup.letter", "#!cp");
    write(&mut app, " -a");
    app.advance(PAUSE);
    assert_eq!(script.bytes(), b"#!cp", "it is written when the person says");
    app.window(0).close();
    app.expect(Role::AlertDialog, "Save the changes to backup.letter?");
    says(&mut app, "What you leave out stays under Earlier versions.");
    button(&mut app, "Don't save");
    assert_eq!(app.windows(), 0);
    assert_eq!(script.bytes(), b"#!cp");

    app.open_files([&script]);
    app.settle();
    assert_eq!(app.window(0).document_bytes(), b"#!cp");
    write(&mut app, " -r");
    app.window(0).close();
    button(&mut app, "Save");
    assert_eq!(app.windows(), 0);
    assert_eq!(script.bytes(), b"#!cp -r");
}

#[test]
fn closing_a_document_that_saves_by_itself_asks_nothing() {
    let mut app = TestApp::new(app());
    let trip = app.open_document("Trip.letter", "Dear lake");
    write(&mut app, "!");
    app.window(0).close();
    assert_eq!(app.windows(), 0);
    assert_eq!(trip.bytes(), b"Dear lake!");
}

#[test]
fn a_file_that_another_program_changed_is_read_again() {
    let mut app = TestApp::new(app());
    let trip = app.open_document("Trip.letter", "Dear lake");
    trip.write("Dear river");
    app.settle();
    assert_eq!(app.window(0).document_bytes(), b"Dear river");
    says(&mut app, "Read again, since another program changed it.");
    app.click(Role::Link, "Undo");
    app.settle();
    assert_eq!(app.window(0).document_bytes(), b"Dear lake");
    trip.write("Dear sea");
    app.settle();
    says(&mut app, "Yours is not saved.");
    button(&mut app, "Use the other");
    trip.write("Dear stream");
    app.settle();
    says(&mut app, "Read again");
    write(&mut app, "!");
    assert!(!all(&mut app).contains("Read again"), "its Undo would take back the person's own");
}

#[test]
fn two_changes_of_one_file_are_the_persons_to_choose_from() {
    let ask = |app: &mut TestApp| {
        let trip = app.open_document("Trip.letter", "Dear lake");
        write(app, "!");
        trip.write("Dear river");
        app.settle();
        app.advance(PAUSE);
        assert_eq!(app.window(0).doc_state(), DocState::Conflict);
        assert_eq!(trip.bytes(), b"Dear river", "the other's change stands until then");
        says(app, "Yours is not saved.");
        trip
    };
    let mut app = TestApp::new(app());
    let trip = ask(&mut app);
    button(&mut app, "Keep mine");
    assert_eq!(trip.bytes(), b"Dear lake!");
    assert_eq!(app.window(0).doc_state(), DocState::Saved);

    drop(app);
    let mut app = TestApp::new(self::app());
    let trip = ask(&mut app);
    button(&mut app, "Use the other");
    assert_eq!(app.window(0).document_bytes(), b"Dear river");
    assert_eq!(trip.bytes(), b"Dear river");

    drop(app);
    let mut app = TestApp::new(self::app());
    let trip = ask(&mut app);
    button(&mut app, "Keep both");
    assert_eq!(trip.bytes(), b"Dear river");
    assert_eq!(titles(&mut app)[0], "Trip (2).letter");
    let beside = trip.path().with_file_name("Trip (2).letter");
    assert_eq!(std::fs::read(beside).unwrap(), b"Dear lake!");
}

#[test]
fn a_second_file_beside_one_that_was_handed_over_by_itself_is_asked_for() {
    let docd = StandIn::new(true);
    let theirs = docd.file("Trip.letter", b"Dear lake");
    let (mut app, served) = opened_with(&docd, &theirs);
    write(&mut app, "!");
    docd.write(&theirs, b"Dear river");
    app.advance(PAUSE);
    assert_eq!(app.window(0).doc_state(), DocState::Conflict);
    button(&mut app, "Keep both");
    assert!(!served.with_file_name("Trip (2).letter").exists(), "it would go with the app");
    assert_eq!(app.open_dialog(), Some(DialogKind::FileChooser));
    assert!(format!("{:?}", app.reader()).contains("Trip (2).letter"), "the name to offer");
    let mine = docd.file("Mine.letter", b"");
    app.answer_file_chooser([&mine]);
    app.settle();
    assert_eq!(std::fs::read(&mine).unwrap(), b"Dear lake!");
    assert_eq!(std::fs::read(&theirs).unwrap(), b"Dear river");
    assert_eq!(titles(&mut app), ["Mine.letter"]);
}

#[test]
fn a_file_that_went_can_be_saved_again() {
    let mut app = TestApp::new(app());
    let trip = app.open_document("Trip.letter", "Dear lake");
    trip.remove();
    app.settle();
    says(&mut app, "You have the last copy open.");
    write(&mut app, "!");
    app.advance(PAUSE);
    assert!(!trip.path().exists(), "it is not made again unasked");
    button(&mut app, "Save it again");
    assert_eq!(trip.bytes(), b"Dear lake!");
}

#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "without docd only Linux says where a file went")]
fn a_file_thrown_away_is_said_to_be_in_the_trash_and_stays_as_it_is_there() {
    let mut app = TestApp::new(app());
    let trip = app.open_document("Trip.letter", "Dear lake");
    let thrown_away = trip.path().with_file_name(".local/share/Trash/files/Trip.letter");
    std::fs::create_dir_all(thrown_away.parent().unwrap()).unwrap();
    std::fs::rename(trip.path(), &thrown_away).unwrap();
    app.settle();
    says(&mut app, "This file is in the Trash.");
    write(&mut app, "!");
    app.advance(PAUSE);
    assert_eq!(std::fs::read(&thrown_away).unwrap(), b"Dear lake", "what is there is as it was");
    assert!(!trip.path().exists(), "it is not made again unasked");
    // This test's computer has no Trash to take it out of.
    button(&mut app, "Put it back");
    says(&mut app, "The Trash cannot be reached now.");
    assert_eq!(app.window(0).document_bytes(), b"Dear lake!");
}

#[test]
fn documents_are_saved_as_the_person_chose_in_settings() {
    let mut app = TestApp::new(app());
    let trip = app.open_document("Trip.letter", "Dear lake");
    app.save_when_asked(false);
    write(&mut app, "!");
    app.advance(PAUSE);
    app.window(0).set_focused(false);
    app.settle();
    assert_eq!(trip.bytes(), b"Dear lake", "nobody said so");
    assert_eq!(app.window(0).doc_state(), DocState::Edited);
    app.window(0).set_focused(true);
    press(&mut app, "Ctrl+S");
    assert_eq!(trip.bytes(), b"Dear lake!");
    app.save_when_asked(true);
    write(&mut app, "!");
    app.advance(PAUSE);
    assert_eq!(trip.bytes(), b"Dear lake!");
    app.window(0).set_focused(false);
    app.settle();
    assert_eq!(trip.bytes(), b"Dear lake!!");
}

#[test]
fn what_has_no_name_is_known_by_its_first_words() {
    let long = "Everything we said about the kitchen when Dana was here, in April";
    let shown = "Everything we said about the kitchen when Dana was";
    assert_eq!(first_words(long).as_deref(), Some(shown));
    assert_eq!(first_words("\n# \n  Dogs and cats \nfish").as_deref(), Some("Dogs and cats"));
    assert_eq!(first_words(&"語".repeat(80)), Some("語".repeat(50)));
    assert_eq!(first_words("\n --- \n"), None);
    assert_eq!(as_name("..Rent 3/4\tand more. "), "Rent 3 4 and more");
}

#[test]
fn settings_lists_what_was_never_saved_and_what_is_deleted_there_is_gone() {
    let mut app = TestApp::new(app());
    write(&mut app, "Dogs and cats");
    app.advance(PAUSE);
    let listed = [("“Dogs and cats”".to_owned(), "3 words".to_owned())];
    assert_eq!(app.never_saved(), listed);
    let mut app = app.restarted(Ending::Quit, self::app());
    assert_eq!(app.window(0).document_bytes(), b"Dogs and cats");
    assert_eq!(app.never_saved(), listed);
    app.delete_never_saved();
    assert_eq!(app.never_saved(), []);
    let mut app = app.restarted(Ending::Quit, self::app());
    assert_eq!(app.window(0).document_bytes(), b"");
}

/// The letter "Trip.letter", with the sheet of its title open.
fn title_pressed() -> (TestApp, TestFile) {
    let mut app = TestApp::new(app());
    let trip = app.open_document("Trip.letter", "Dear lake");
    app.window(0).press_title();
    app.expect(Role::TextField, "Name");
    (app, trip)
}

#[test]
fn the_title_opens_a_sheet_that_renames_the_file() {
    let (mut app, trip) = title_pressed();
    says(&mut app, "Saved now. It saves by itself.");
    // All but the ending is selected, so that it stays as one types.
    app.type_text("Lake");
    press(&mut app, "Enter");
    app.expect_none(Role::TextField, "Name");
    assert_eq!(titles(&mut app), ["Lake.letter"]);
    assert!(!trip.path().exists());
    let renamed = trip.path().with_file_name("Lake.letter");
    assert_eq!(std::fs::read(&renamed).unwrap(), b"Dear lake");
    // It goes on in the file of the new name.
    write(&mut app, "!");
    app.advance(PAUSE);
    assert_eq!(std::fs::read(&renamed).unwrap(), b"Dear lake!");
    // A press beside the sheet does as Enter does, and Escape leaves the
    // name, wherever in the sheet the keyboard is.
    for tabs in 0..4 {
        app.window(0).press_title();
        says(&mut app, "Saved now. It saves by itself.");
        app.type_text("Sea");
        (0..tabs).for_each(|_| press(&mut app, "Tab"));
        press(&mut app, "Escape");
        app.expect_none(Role::TextField, "Name");
        assert_eq!(titles(&mut app), ["Lake.letter"], "after {tabs} Tabs");
    }
}

#[test]
fn a_name_that_another_file_has_stays_that_files() {
    let (mut app, trip) = title_pressed();
    let other = trip.path().with_file_name("Lake.letter");
    std::fs::write(&other, "another").unwrap();
    app.type_text("Lake");
    press(&mut app, "Enter");
    assert_eq!(titles(&mut app), ["Trip.letter"]);
    assert_eq!(std::fs::read(&other).unwrap(), b"another");
    says(&mut app, "It has the name and the folder it had.");
}

#[test]
fn the_sheet_of_the_title_leads_to_the_versions_and_to_a_copy() {
    let (mut app, _trip) = title_pressed();
    app.click(Role::Button, "Copy as new");
    app.settle();
    assert_eq!(titles(&mut app), ["Trip.letter", "Untitled"]);
    assert_eq!(app.window(1).document_bytes(), b"Dear lake");
}

#[test]
fn the_title_of_what_has_no_name_asks_for_one() {
    let mut app = TestApp::new(app());
    let folder = app.test_folder();
    write(&mut app, "Dogs");
    app.window(0).press_title();
    app.expect_none(Role::TextField, "Name");
    app.answer_file_chooser([folder.path().join("Pets.letter")]);
    app.settle();
    assert_eq!(titles(&mut app), ["Pets.letter"]);
    assert_eq!(std::fs::read(folder.path().join("Pets.letter")).unwrap(), b"Dogs");
}

#[test]
fn a_renamed_file_stays_the_documents_own() {
    let mut app = TestApp::new(app());
    let mut trip = app.open_document("Trip.letter", "Dear lake");
    trip.rename("Lake trip.letter");
    app.settle();
    assert_eq!(titles(&mut app)[0], "Lake trip.letter");
    write(&mut app, "!");
    app.advance(PAUSE);
    assert_eq!(trip.bytes(), b"Dear lake!");
}

#[test]
fn a_file_with_letters_the_app_cannot_read_is_saved_only_by_the_person() {
    let mut app = TestApp::new(app());
    let trip = app.open_document("Trip.letter", b"Dear \xff lake");
    says(&mut app, "It is saved only when you press Save.");
    write(&mut app, "!");
    app.advance(PAUSE);
    assert_eq!(trip.bytes(), b"Dear \xff lake");
    press(&mut app, "Ctrl+S");
    assert_eq!(trip.bytes(), "Dear \u{fffd} lake!".as_bytes());
}

#[test]
fn a_kind_that_cannot_hold_it_all_is_kept_only_when_the_person_says() {
    let mut app = TestApp::new(app());
    let plain = app.open_document("Trip.txt", "Dear lake");
    write(&mut app, "*now*");
    app.advance(PAUSE);
    assert_eq!(plain.bytes(), b"Dear lake");
    says(&mut app, "A TXT file cannot hold all of this.");
    button(&mut app, "Keep TXT");
    assert_eq!(plain.bytes(), b"Dear lakenow");
}

#[test]
fn a_file_that_cannot_be_read_says_why() {
    let mut app = TestApp::new(app());
    let _broken = app.open_document("Trip.letter", "broken");
    app.expect(Role::Heading, "Trip.letter could not be opened");
    says(&mut app, "The file is damaged, or it is not what its name says.");
    app.window(0).close();
    assert_eq!(app.windows(), 0);
}

#[test]
fn new_and_open_from_the_menu_make_windows() {
    let mut app = TestApp::new(app());
    let folder = app.test_folder();
    write(&mut app, "One");
    press(&mut app, "Ctrl+N");
    assert_eq!(titles(&mut app), ["Untitled", "Untitled 2"]);
    let trip = folder.file("Trip.letter", "Dear lake");
    press(&mut app, "Ctrl+O");
    app.answer_file_chooser([trip.path()]);
    app.settle();
    assert_eq!(titles(&mut app), ["Untitled", "Trip.letter"], "the empty one made room");
}

#[test]
fn an_earlier_version_can_be_looked_at_and_taken_back() {
    let mut app = TestApp::new(app());
    let trip = app.open_document("Trip.letter", "Dear lake");
    app.advance(Duration::from_secs(3600));
    write(&mut app, "!");
    press(&mut app, "Ctrl+S");
    app.advance(Duration::from_secs(3600));
    write(&mut app, "?");
    press(&mut app, "Ctrl+S");
    app.run(super::commands::Cmd::Revert);
    app.settle();
    assert_eq!(titles(&mut app)[0], "Trip.letter: earlier versions");
    button(&mut app, "Older");
    button(&mut app, "Older");
    says(&mut app, "kept when you opened it");
    button(&mut app, "Restore this one");
    assert_eq!(titles(&mut app)[0], "Trip.letter");
    assert_eq!(app.window(0).document_bytes(), b"Dear lake");
    press(&mut app, "Ctrl+Z");
    assert_eq!(app.window(0).document_bytes(), b"Dear lake!?");
    press(&mut app, "Ctrl+Shift+Z");
    app.advance(PAUSE);
    assert_eq!(trip.bytes(), b"Dear lake");
}

#[test]
fn the_versions_name_the_computer_only_where_a_version_is_its_copy() {
    let mut app = TestApp::new(app());
    let trip = app.open_document("Trip.letter", "Dear lake");
    write(&mut app, "!");
    press(&mut app, "Ctrl+S");
    app.run(super::commands::Cmd::Revert);
    app.settle();
    app.expect(Role::Label, "Saved in this app");
    app.expect_none(Role::Label, "The computer's hourly copy");
    app.expect_none(Role::Label, "Atlas shows the same list under Previous versions");
    button(&mut app, "Done");
    trip.write("Dear river");
    app.keep_hourly_version(&trip);
    app.run(super::commands::Cmd::Revert);
    app.settle();
    app.expect(Role::Label, "The computer's hourly copy");
}

#[test]
fn a_copy_of_an_earlier_version_is_a_new_document() {
    let mut app = TestApp::new(app());
    let trip = app.open_document("Trip.letter", "Dear lake");
    write(&mut app, "!");
    press(&mut app, "Ctrl+S");
    app.run(super::commands::Cmd::Revert);
    app.settle();
    button(&mut app, "Older");
    button(&mut app, "Copy as new");
    assert_eq!(titles(&mut app), ["Trip.letter: earlier versions", "Untitled"]);
    assert_eq!(app.window(1).document_bytes(), b"Dear lake");
    assert_eq!(trip.bytes(), b"Dear lake!");
}

#[test]
fn the_start_page_opens_what_was_there_last_and_goes() {
    let start = || app().start_page(StartPage::new);
    let mut app = TestApp::new(start());
    says(&mut app, "Files you open show up here");
    button(&mut app, "New document");
    assert_eq!(titles(&mut app), ["Untitled"]);
    let _trip = app.open_document("Trip.letter", "Dear lake");
    app.window(0).close();

    let mut app = app.restarted(Ending::Quit, start());
    app.expect(Role::ListItem, "Trip.letter");
    app.double_click(Role::ListItem, "Trip.letter");
    assert_eq!(titles(&mut app), ["Trip.letter"]);
    assert_eq!(app.window(0).document_bytes(), b"Dear lake");
}

#[test]
fn the_app_tells_its_component_what_changed_the_document() {
    let mut app = TestApp::new(app());
    let trip = app.open_document("Trip.letter", "Dear lake");
    trip.write("Dear river");
    app.settle();
    says(&mut app, "told: Reloaded");
}

/// A letter's window with a menu bar over the command bar, and a field that
/// takes the keyboard.
struct Menued(Doc<Letter>);

impl SetsValue<String> for Cmd {
    fn with_value(self, value: String) -> Cmd {
        match self {
            Cmd::Say(_) => Cmd::Say(value),
            other => other,
        }
    }
}

impl Component for Menued {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        let words = text_field(&self.0.get().0, Cmd::Say);
        let bar = command_bar_of(|bar| bar.push(item(Cmd::Say("!".to_owned()))));
        let menus = menu_bar![menu::file![], menu::edit![]];
        col![menus, bar, words.accessible_name(Text::verbatim("Letter"))].into_element()
    }

    fn run(&mut self, command: Cmd, cx: &mut Cx<Menued>) {
        if let Cmd::Say(words) = command {
            cx.undo(Cmd::Put(self.0.get().0.clone()));
            self.0.edit().0.push_str(&words);
        }
    }
}

/// The person writes, the file is saved, and they go back to what it was.
#[test]
fn an_earlier_version_is_chosen_in_the_file_menu() {
    let mut app = TestApp::new(App::new("org.example.letters").documents(Menued));
    let _trip = app.open_document("Trip.letter", "Dear lake");
    write(&mut app, ", more");
    app.advance(PAUSE);
    app.settle();
    app.click(Role::MenuItem, "File");
    app.settle();
    app.click(Role::MenuItem, "Revert to…");
    app.settle();
    app.expect(Role::Button, "Older");
}

#[test]
fn the_file_menu_has_what_documents_are_done_with() {
    let mut app = TestApp::new(App::new("org.example.letters").documents(Menued));
    let _trip = app.open_document("Trip.letter", "Dear lake");
    app.click(Role::MenuItem, "File");
    app.settle();
    assert_eq!(
        app.find(Role::Menu, "").items(),
        [
            "New",
            "Open…",
            "Open recent",
            "Save",
            "Save as…",
            "Export…",
            "Move to…",
            "Revert to…",
            "Print or save as PDF…",
            "Close",
            "Quit",
        ]
    );
}

/// A letter with a bar of commands and two fields, any of which the focus can
/// be in.
struct Signed(Doc<Letter>);

impl Component for Signed {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        let words = &self.0.get().0;
        let bar = command_bar_of(|bar| bar.push(item(Cmd::Say("!".to_owned()))));
        let body = text_field(words, Cmd::Say).accessible_name(Text::data("Body")).id("body");
        let name = text_field(words, Cmd::Say).accessible_name(Text::data("Name")).id("name");
        col![bar, body, name].into_element()
    }

    fn run(&mut self, _command: Cmd, _cx: &mut Cx<Signed>) {}
}

/// The window shows nothing while its file is read, and the person types.
#[test]
fn what_a_document_is_written_in_has_the_focus_as_it_shows() {
    let signed = || App::new("org.example.letters").documents(Signed);
    let mut app = TestApp::new(signed());
    assert!(app.find(Role::TextField, "Body").has_focus());
    let _trip = app.open_document("Trip.letter", "Dear lake");
    assert_eq!(app.windows(), 1);
    assert!(app.find(Role::TextField, "Body").has_focus(), "in place of a new letter");
    let _more = app.open_document("More.letter", "Dear ferry");
    assert_eq!(app.windows(), 2);
    assert!(app.find(Role::TextField, "Body").has_focus(), "in a window of its own");
    press(&mut app, "Tab");
    assert!(app.find(Role::TextField, "Name").has_focus());
    let mut app = app.restarted(Ending::SignOut, signed());
    app.settle();
    assert_eq!(app.windows(), 2);
    assert!(app.find(Role::TextField, "Name").has_focus(), "where it was");
}

/// A letter that is only read: nothing in its window takes the focus.
struct Read(Doc<Letter>);

impl Component for Read {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        col![menu_bar![menu::file![]], text(Text::data(&self.0.get().0))].into_element()
    }

    fn run(&mut self, _command: Cmd, _cx: &mut Cx<Read>) {}
}

/// The menu is made again as it shows, for a view that was built anew.
#[test]
fn a_file_menu_stays_whole_as_the_file_changes_where_nothing_has_the_focus() {
    let mut app = TestApp::new(App::new("org.example.letters").documents(Read));
    let trip = app.open_document("Trip.letter", "Dear lake");
    assert!(app.focused().is_none());
    app.click(Role::MenuItem, "File");
    app.settle();
    let items = app.find(Role::Menu, "").items();
    assert_eq!(items.len(), 11, "{items:?}");
    trip.write("Dear sea");
    app.advance(PAUSE);
    app.settle();
    assert!(format!("{:?}", app.reader()).contains("Dear sea"));
    assert_eq!(app.find(Role::Menu, "").items(), items);
}

/// The sheet of the title has the keyboard as the reader opens a menu.
#[test]
fn a_menu_that_the_reader_opens_beside_the_title_s_sheet_is_about_the_window() {
    let mut app = TestApp::new(App::new("org.example.letters").documents(Menued));
    let _trip = app.open_document("Trip.letter", "Dear lake");
    app.window(0).press_title();
    app.expect(Role::TextField, "Name");
    app.find(Role::MenuItem, "File").perform(Action::Expand);
    app.settle();
    app.expect_none(Role::TextField, "Name");
    let items = app.find(Role::Menu, "").items();
    assert_eq!(items.len(), 11, "{items:?}");
}

#[test]
fn the_file_menu_opens_the_earlier_versions() {
    let mut app = TestApp::new(App::new("org.example.letters").documents(Menued));
    let _trip = app.open_document("Trip.letter", "Dear lake");
    app.click(Role::TextField, "Letter");
    write(&mut app, "!");
    app.advance(PAUSE);
    app.click(Role::MenuItem, "File");
    app.settle();
    app.click(Role::MenuItem, "Revert to…");
    app.settle();
    button(&mut app, "Older");
}

#[test]
fn a_document_prints_on_the_paper_chosen_in_settings() {
    let mut app = TestApp::new(app());
    app.choose_paper(file_work::apps::Paper::A4);
    let trip = app.open_document("Trip.letter", "Dear lake");
    press(&mut app, "Ctrl+P");
    assert_eq!(app.open_dialog(), Some(DialogKind::Print));
    assert!(app.find(Role::ComboBox, "Paper").value().starts_with("A4,"));
    button(&mut app, "Save…");
    let pdf = trip.path().with_extension("pdf");
    app.answer_file_chooser([&pdf]);
    app.settle();
    let (width, height) = Pdf::read(&std::fs::read(pdf).unwrap()).size(0);
    assert_eq!((width.round(), height.round()), (595.0, 842.0));
}

#[test]
fn a_message_is_under_the_menus_and_an_earlier_version_has_none() {
    let mut app = TestApp::new(App::new("org.example.letters").documents(Menued));
    let trip = app.open_document("Trip.letter", "Dear lake");
    write(&mut app, "!");
    press(&mut app, "Ctrl+S");
    write(&mut app, "?");
    trip.write("Dear sea");
    app.advance(PAUSE);
    let row = |app: &mut TestApp, role, name| app.middle_of(role, name).1;
    let menus = row(&mut app, Role::MenuItem, "File");
    let commands = row(&mut app, Role::Button, "Say more");
    let message = row(&mut app, Role::Button, "Keep mine");
    assert!(menus < commands && commands < message, "{menus} {commands} {message}");
    assert!(message < row(&mut app, Role::TextField, "Letter"));
    button(&mut app, "Keep mine");

    app.click(Role::TextField, "Letter");
    let on = |app: &mut TestApp| app.focused().map(|found| found.text());
    let letter = on(&mut app);
    app.run(super::commands::Cmd::Revert);
    app.settle();
    app.settle();
    app.expect_none(Role::MenuItem, "File");
    app.expect_none(Role::Button, "Say more");
    assert_ne!(on(&mut app), letter, "a picture of the letter has no focus");
}
