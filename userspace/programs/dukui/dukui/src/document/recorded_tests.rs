// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Recordings of an app with documents: one that plays them stands where
//! the app stood, with the documents as they were read then, and neither
//! reads a file nor writes one.

use std::path::Path;
use std::process::Command;
use std::time::Duration;

use file_work::apps::Refused;

use super::commands::Cmd as Shell;
use super::disk::Moved;
use super::drafts::Drafts;
use super::package::PackageWriter;
use super::start::StartPage;
use super::tests_letter::{Letter, button, press, says, titles};
use super::window::{free_name_beside, moved};
use crate::access::Role;
use crate::file::service::{NotDone, Service};
use crate::file::tests::Folder;
use crate::file::within::keep_within;
use crate::print::PrintOutcome;
use crate::recording::play::{GoesOn, Played};
use crate::testing::{Ending, TestApp};
use crate::{
    App, Commands, Component, Cx, Doc, DocState, Element, FileRef, IntoElement, Recording, Text,
    col, text,
};

/// Past the pause after which a change is written.
const PAUSE: Duration = Duration::from_secs(3);

/// The app's own component.
struct Page {
    letter: Doc<Letter>,
    printed: Option<PrintOutcome>,
}

#[derive(Commands)]
#[commands(prefix = "recorded-letter")]
enum PageCommand {
    /// Writes this at the letter's end.
    #[command(internal)]
    Say(String),
    /// Has this be the letter, which takes a change back.
    #[command(internal)]
    Put(String),
    #[command(internal, uses("print"))]
    Print,
    #[command(internal)]
    Printed(PrintOutcome),
}

impl Component for Page {
    type Command = PageCommand;

    fn view(&self) -> Element<PageCommand> {
        let printed = self.printed.as_ref().map(|how| text(Text::data(&format!("{how:?}"))));
        // As much as a page shows of a long one.
        let words: String = self.letter.get().0.chars().take(100).collect();
        col![text(Text::data(&words)), printed].into_element()
    }

    fn run(&mut self, command: PageCommand, cx: &mut Cx<Page>) {
        match command {
            PageCommand::Say(words) => {
                cx.undo(PageCommand::Put(self.letter.get().0.clone()));
                self.letter.edit().0.push_str(&words);
            }
            PageCommand::Put(words) => {
                let before = std::mem::replace(&mut self.letter.edit().0, words);
                cx.undo(PageCommand::Put(before));
            }
            PageCommand::Print => {
                let job = crate::Document::print_job(&*self.letter.get());
                cx.print(job.expect("a letter prints"), PageCommand::Printed);
            }
            PageCommand::Printed(outcome) => self.printed = Some(outcome),
        }
    }
}

fn letters() -> App {
    App::new("org.example.recorded-letters").documents(|letter| Page { letter, printed: None })
}

/// Has the person write `words` at the end of the letter that shows.
fn write(app: &mut TestApp, words: &str) {
    app.run(PageCommand::Say(words.to_owned()));
    app.settle();
}

/// All that the person sees of the app's windows.
fn stands(app: &mut TestApp) -> Vec<(String, String)> {
    let titles = titles(app);
    let said = (0..titles.len()).map(|n| {
        let _ = app.window(n);
        app.all_said()
    });
    let said: Vec<String> = said.collect();
    titles.into_iter().zip(said).collect()
}

/// `recording`, written as text and read again.
fn read_again(recording: &Recording) -> Recording {
    Recording::parse(&recording.text().unwrap()).unwrap()
}

/// Plays what `app` recorded in another that `make` makes, which must stand
/// as `app` does. No file of `app`'s is there any more.
#[track_caller]
fn plays_as_it_was(mut app: TestApp, make: fn() -> App) -> TestApp {
    let stood = stands(&mut app);
    let recording = read_again(&app.recording());
    drop(app);
    let mut app = TestApp::new(make());
    let played = app.replay(&recording);
    assert!(played.is_whole(), "{played}");
    assert_eq!(stands(&mut app), stood);
    app
}

#[test]
fn a_document_that_saved_itself_comes_back_with_its_undo_and_without_its_file() {
    let mut app = TestApp::new(letters());
    let trip = app.open_document("Trip.letter", "Dear lake");
    // Past the first number by which the two apps are compared.
    for _ in 0..60 {
        write(&mut app, ".");
        app.advance(PAUSE);
    }
    assert_eq!(trip.bytes(), format!("Dear lake{}", ".".repeat(60)).into_bytes());
    write(&mut app, "!");
    write(&mut app, "?");
    press(&mut app, "Ctrl+Z");
    let path = trip.path().to_owned();
    drop(trip);

    let mut again = plays_as_it_was(app, letters);
    assert_eq!(again.window(0).document_bytes(), [b"Dear lake", &[b'.'; 60][..], b"!"].concat());
    press(&mut again, "Ctrl+Shift+Z");
    assert!(again.window(0).document_bytes().ends_with(b"!?"));
    for _ in 0..62 {
        press(&mut again, "Ctrl+Z");
    }
    assert_eq!(again.window(0).document_bytes(), b"Dear lake");
    assert!(!path.exists(), "nothing writes the file that is not there");
}

#[test]
fn what_another_program_wrote_is_played() {
    let mut app = TestApp::new(letters());
    let trip = app.open_document("Trip.letter", "Dear lake");
    trip.write("Dear river");
    app.settle();
    says(&mut app, "Read again, since another program changed it.");
    write(&mut app, "!");
    trip.write(b"Dear \xff sea of ice");
    app.settle();
    app.advance(PAUSE);
    assert_eq!(app.window(0).doc_state(), DocState::Conflict);
    let mut app = plays_as_it_was(app, letters);
    assert_eq!(app.window(0).doc_state(), DocState::Conflict);
}

#[test]
fn a_file_that_got_another_name_and_went_is_played() {
    let mut app = TestApp::new(letters());
    let mut trip = app.open_document("Trip.letter", "Dear lake");
    trip.rename("Lake trip.letter");
    app.settle();
    std::fs::remove_file(trip.path()).unwrap();
    app.settle();
    write(&mut app, "!");
    app.advance(PAUSE);
    says(&mut app, "Lake trip.letter");
    plays_as_it_was(app, letters);
}

#[test]
fn a_new_name_that_the_watch_told_first_is_played() {
    let mut app = TestApp::new(letters());
    let mut trip = app.open_document("Trip.letter", "Dear lake");
    trip.rename("Lake.letter");
    app.settle();
    // What gave the file that name ends only now.
    app.run(Shell::Moved(Ok(Moved { file: FileRef::at(trip.path()), stamps: None })));
    app.settle();
    plays_as_it_was(app, letters);
}

#[test]
fn a_new_name_an_earlier_version_and_a_copy_are_played() {
    let mut app = TestApp::new(letters());
    let _trip = app.open_document("Trip.letter", "Dear lake");
    app.window(0).press_title();
    app.expect(Role::TextField, "Name");
    app.type_text("Lake");
    press(&mut app, "Enter");
    app.advance(Duration::from_secs(3600));
    write(&mut app, "!");
    press(&mut app, "Ctrl+S");
    app.run(Shell::Revert);
    app.settle();
    button(&mut app, "Older");
    let mut app = plays_as_it_was(app, letters);
    assert_eq!(titles(&mut app)[0], "Lake.letter: earlier versions");
    button(&mut app, "Restore this one");
    assert_eq!(app.window(0).document_bytes(), b"Dear lake");
    app.window(0).press_title();
    button(&mut app, "Copy as new");
    assert_eq!(titles(&mut app), ["Lake.letter", "Untitled"]);
    plays_as_it_was(app, letters);
}

#[test]
fn a_document_with_no_name_is_kept_asked_about_and_saved_as_it_was_then() {
    let mut app = TestApp::new(letters());
    write(&mut app, "Dogs");
    app.advance(PAUSE);
    let mut app = app.restarted(Ending::Crash, letters());
    app.settle();
    says(&mut app, "Brought back after the app stopped at ");
    app.window(0).close();
    app.expect(Role::AlertDialog, "Keep this before you close it?");
    let mut app = plays_as_it_was(app, letters);
    button(&mut app, "Back");
    let folder = app.test_folder();
    press(&mut app, "Ctrl+S");
    app.answer_file_chooser([folder.path().join("Pets.letter")]);
    app.settle();
    assert_eq!(titles(&mut app), ["Pets.letter"]);
    let mut app = plays_as_it_was(app, letters);
    assert_eq!(app.window(0).document_bytes(), b"Dogs");
}

#[test]
fn a_start_page_and_a_print_are_played() {
    let start = || letters().start_page(StartPage::new);
    let mut app = TestApp::new(start());
    says(&mut app, "Files you open show up here");
    button(&mut app, "New document");
    write(&mut app, "Dogs");
    app.run(PageCommand::Print);
    app.answer_print(PrintOutcome::Failed(Text::verbatim("No paper.")));
    says(&mut app, "No paper.");
    app.run(PageCommand::Print);
    app.answer_print(PrintOutcome::Printed);
    plays_as_it_was(app, start);
}

/// What an app says of its playing that has `more` after "Dogs" was
/// written.
fn ends_at(more: impl FnOnce(&mut TestApp)) -> String {
    let mut app = TestApp::new(letters());
    write(&mut app, "Dogs");
    more(&mut app);
    let recording = read_again(&app.recording());
    drop(app);
    let mut app = TestApp::new(letters());
    let played = app.replay(&recording);
    assert_eq!(app.window(0).document_bytes(), b"Dogs", "it stands as far as it came");
    played.to_string()
}

#[test]
fn a_document_that_no_recording_has_room_for_ends_it_and_says_so() {
    let large = "a".repeat((4 << 20) + 1);
    let said = ends_at(|app| drop(app.open_document("Large.letter", &large)));
    assert!(said.ends_with("carried a document of more than 4 MB, which no recording holds"));
}

/// The app that starts in the place of `app`, which was ended by force, and
/// goes on from the first `steps` commands of what that recorded.
fn next_of(mut app: TestApp, gone: &str) -> (TestApp, Played) {
    let text = app.recording().text().unwrap();
    assert!(text.contains(gone), "{text}");
    let recording = Recording::parse(&text.replace(gone, "recorded-letter.gone")).unwrap();
    let mut next = app.restarted(Ending::Crash, letters());
    next.goes_on = GoesOn::AsNext;
    let played = next.replay(&recording);
    (next, played)
}

#[test]
fn what_a_part_of_a_recording_does_not_know_is_not_written_over() {
    let mut app = TestApp::new(letters());
    write(&mut app, "Dogs");
    app.advance(PAUSE);
    app.run(PageCommand::Print);
    app.answer_print(PrintOutcome::Canceled);
    write(&mut app, " and bicycles");
    app.advance(PAUSE);

    let (mut next, played) = next_of(app, "recorded-letter.print");
    assert!(!played.is_whole(), "{played}");
    next.settle();
    assert_eq!(next.window(0).document_bytes(), b"Dogs");
    write(&mut next, "!");
    next.advance(PAUSE);
    let mut later = next.restarted(Ending::Crash, letters());
    let mut had: Vec<_> = (0..later.windows()).map(|n| later.window(n).document_bytes()).collect();
    had.sort();
    assert_eq!(had, [&b"Dogs and bicycles"[..], b"Dogs!"]);
}

#[test]
fn an_app_that_goes_on_from_a_recording_saves_the_file_it_knows() {
    let mut app = TestApp::new(letters());
    let trip = app.open_document("Trip.letter", "Dear lake");
    write(&mut app, "!");
    app.advance(PAUSE);
    let recording = read_again(&app.recording());
    let mut next = app.restarted(Ending::Crash, letters());
    next.goes_on = GoesOn::AsNext;
    assert!(next.replay(&recording).is_whole());
    write(&mut next, "?");
    next.advance(PAUSE);
    assert_eq!(trip.bytes(), b"Dear lake!?");
    assert_eq!(next.window(0).doc_state(), DocState::Saved);
}

#[test]
fn a_draft_is_no_other_folder_than_one_of_the_app_s() {
    let drafts = Drafts::of(Path::new("/tmp/data"));
    assert!(drafts.draft(&Drafts::id(7)).is_some());
    for id in ["", ".", "..", "../../../notes", "/etc", "0000000000000007/..", "000000000000000G"] {
        assert!(drafts.draft(id).is_none(), "{id}");
    }
}

/// Set for the process that [`a_document_makes_no_file_outside`] starts, since
/// what it tries holds for a whole process.
const APART: &str = "DUKUI_TEST_DOCUMENT_WITHIN";

#[test]
fn a_document_makes_no_file_outside() {
    if let Some(root) = std::env::var_os(APART) {
        return stay_within(Path::new(&root));
    }
    let folder = Folder::new();
    std::fs::create_dir(folder.0.join("run")).unwrap();
    for name in ["run/mine.letter", "theirs.letter"] {
        std::fs::write(folder.0.join(name), name).unwrap();
    }
    let ran = Command::new(std::env::current_exe().unwrap())
        .args(["document::recorded_tests::a_document_makes_no_file_outside", "--exact"])
        .env(APART, &folder.0)
        .output()
        .unwrap();
    assert!(ran.status.success(), "{}", String::from_utf8_lossy(&ran.stdout));
    let names = std::fs::read_dir(&folder.0).unwrap().map(|entry| entry.unwrap().file_name());
    let mut names: Vec<_> = names.collect();
    names.sort();
    assert_eq!(names, ["run", "theirs.letter"]);
}

fn stay_within(root: &Path) {
    keep_within(root.join("run"));
    let [mine, theirs] = ["run/mine.letter", "theirs.letter"].map(|at| FileRef::at(root.join(at)));
    let outside = FileRef::at(root);
    assert!(moved(&theirs, Some("other.letter"), None).is_err());
    assert!(moved(&theirs, None, Some(&FileRef::at(root.join("run")))).is_err());
    assert!(moved(&mine, None, Some(&outside)).is_err());
    // docd, which is none of the run's, is asked for none of it either.
    let docd = Service::at(root.join("no-docd"), root.join("documents"), false);
    let [mine_at, theirs_at] = [mine.path(), theirs.path()];
    for asked in [
        docd.move_file(&theirs_at, Some("other.letter".into()), None).map(drop),
        docd.move_file(&mine_at, None, Some(root)).map(drop),
        docd.put_back(&theirs_at),
        docd.version(&theirs_at, "1".into()).map(drop),
    ] {
        assert!(matches!(asked, Err(NotDone::Refused(Refused::NotAllowed))), "{asked:?}");
    }
    assert!(matches!(docd.put_back(&mine_at), Err(NotDone::Gone(_))));
    assert_eq!(free_name_beside(&theirs, false), None);
    assert!(PackageWriter::to(root.join("Trip.book")).is_err());
    assert!(free_name_beside(&mine, false).is_some());
    assert!(moved(&mine, Some("ours.letter"), None).is_ok());
}
