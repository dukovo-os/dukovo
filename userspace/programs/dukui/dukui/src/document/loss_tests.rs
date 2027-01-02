// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The moments in which the person's work could be lost: the app ends while
//! a write runs, the disk takes nothing, the file moves meanwhile, or two of
//! these come together. In each it is in a file, in a draft or in a version,
//! or the person is told before it is gone.

use std::ffi::OsString;
use std::path::Path;
use std::time::Duration;

use super::commands::Cmd as Shell;
use super::disk::Moved;
use super::drafts::Drafts;
use super::tests_letter::{Cmd, Letter, all, app, button, opened_with, press, says, titles, write};
use crate::access::Role;
use crate::file::service::stand_in::{Fails, StandIn};
use crate::stored::store::OWN;
use crate::testing::{DialogKind, Ending, TestApp};
use crate::{DocState, FileRef, Origin};

/// Past the pause after which a change is written.
const PAUSE: Duration = Duration::from_secs(3);
/// How long an app runs before a crash is one of its own and not of what it
/// opened again.
const RAN: Duration = Duration::from_secs(11);

/// Has the person write `words`, and leaves what that sets going to run.
fn say(app: &mut TestApp, words: &str) {
    app.run(Cmd::Say(words.to_owned()));
}

/// Quits the app as the person does, and waits for what it writes.
fn quit(app: &mut TestApp) {
    app.press("Ctrl+Q");
    app.settle();
}

/// Whether the file at `path` holds `words`, which are too many to print.
fn holds(path: &Path, words: &str) -> bool {
    std::fs::read(path).unwrap() == words.as_bytes()
}

const LOST: &str = "What you leave out is gone for good.";

#[test]
fn what_is_written_during_the_last_write_outlasts_the_app() {
    for name in ["Trip.letter", "backup.letter"] {
        let mut app = TestApp::new(app());
        let by_hand = name == "backup.letter";
        let trip = app.open_document(name, if by_hand { "#!cp" } else { "Dear lake" });
        let before = String::from_utf8(trip.bytes()).unwrap();
        write(&mut app, "<slow>");
        app.press("Ctrl+S");
        say(&mut app, "!");
        assert_eq!(app.window(0).doc_state(), DocState::Saving);
        quit(&mut app);
        assert_eq!(app.windows(), 0, "nothing is asked");
        let whole = format!("{before}<slow>!").into_bytes();
        let saved = if by_hand { format!("{before}<slow>").into_bytes() } else { whole.clone() };
        assert_eq!(trip.bytes(), saved);
        let mut app = app.restarted(Ending::Crash, self::app());
        assert_eq!(app.window(0).document_bytes(), if by_hand { whole } else { b"".into() });
    }
}

#[test]
fn an_app_does_not_end_over_what_neither_a_file_nor_a_draft_takes() {
    let mut app = TestApp::new(app());
    write(&mut app, "Dogs<nowhere>");
    quit(&mut app);
    app.expect(Role::AlertDialog, "Keep this before you close it?");
    button(&mut app, "Back");
    app.run(Cmd::Put("Dogs".to_owned()));
    quit(&mut app);
    assert_eq!(app.windows(), 0);
    let mut app = app.restarted(Ending::Crash, self::app());
    assert_eq!(app.window(0).document_bytes(), b"Dogs");
}

#[test]
fn a_document_that_leaves_no_copies_is_written_or_asked_about_as_the_app_ends() {
    let mut app = TestApp::new(app());
    let vault = app.open_document("Codes.letter", "secret");
    write(&mut app, "!");
    quit(&mut app);
    assert_eq!(app.windows(), 0);
    assert_eq!(vault.bytes(), b"secret!");

    drop(app);
    let mut app = TestApp::new(self::app());
    let vault = app.open_document("Codes.letter", "#!secret");
    write(&mut app, "!");
    quit(&mut app);
    app.expect(Role::AlertDialog, "Save the changes to Codes.letter?");
    says(&mut app, "This document has no earlier versions.");
    says(&mut app, LOST);
    button(&mut app, "Don't save");
    assert_eq!(app.windows(), 0);
    assert_eq!(vault.bytes(), b"#!secret");
    let mut app = app.restarted(Ending::Crash, self::app());
    assert_eq!(titles(&mut app), ["Untitled"], "nothing is left of what it held");
    assert_eq!(app.window(0).document_bytes(), b"");
}

#[test]
fn a_file_that_was_not_read_whole_stays_so_after_the_app_ends() {
    let mut app = TestApp::new(app());
    let trip = app.open_document("Trip.letter", b"Dear \xff lake");
    write(&mut app, "!");
    app.advance(PAUSE);
    let mut app = app.restarted(Ending::SignOut, self::app());
    app.settle();
    says(&mut app, "Some of it could not be read. It is saved only when you press Save.");
    write(&mut app, "!");
    app.advance(PAUSE);
    assert_eq!(trip.bytes(), b"Dear \xff lake");
    press(&mut app, "Ctrl+S");
    assert_eq!(trip.bytes(), "Dear \u{fffd} lake!!".as_bytes());
}

#[test]
fn a_kind_that_cannot_hold_it_all_is_still_asked_about_after_a_conflict() {
    let mut app = TestApp::new(app());
    let plain = app.open_document("Trip.txt", "Dear lake");
    write(&mut app, "*now*");
    plain.write("Dear river");
    app.settle();
    says(&mut app, "Yours is not saved.");
    button(&mut app, "Keep mine");
    assert_eq!(plain.bytes(), b"Dear river");
    says(&mut app, "A TXT file cannot hold all of this.");
    button(&mut app, "Keep TXT");
    assert_eq!(plain.bytes(), b"Dear lakenow");
    assert_eq!(app.window(0).document_bytes(), b"Dear lake*now*");
}

#[test]
fn saving_as_a_kind_that_cannot_hold_it_all_asks_first() {
    let mut app = TestApp::new(app());
    let folder = app.test_folder();
    write(&mut app, "Dogs *now*");
    press(&mut app, "Ctrl+S");
    let pets = folder.path().join("Pets.txt");
    app.answer_file_chooser([&pets]);
    app.settle();
    says(&mut app, "A TXT file cannot hold all of this.");
    assert!(!pets.exists());
    assert_eq!(titles(&mut app), ["Untitled"]);
    button(&mut app, "Keep TXT");
    assert_eq!(std::fs::read(&pets).unwrap(), b"Dogs now");
    assert_eq!(titles(&mut app), ["Pets.txt"]);
    // It says so of what is there now, and of nothing written later.
    write(&mut app, "*!*");
    app.advance(PAUSE);
    assert_eq!(std::fs::read(&pets).unwrap(), b"Dogs now");
}

#[test]
fn a_file_that_the_document_cannot_go_on_with_is_said() {
    let mut app = TestApp::new(app());
    let folder = app.test_folder();
    write(&mut app, "Dogs");
    let mut save_to = |name: &str| {
        press(&mut app, "Ctrl+S");
        app.answer_file_chooser([folder.path().join(name)]);
        app.settle();
        says(&mut app, "It was not saved there.");
        all(&mut app)
    };
    let why = save_to("Pets.note");
    assert!(why.contains("This app reads files of this kind but does not write them."), "{why}");
    write(&mut app, "<full>");
    press(&mut app, "Ctrl+S");
    app.answer_file_chooser([folder.path().join("Pets.txt")]);
    app.settle();
    says(&mut app, "It was not saved there.");
    assert!(!folder.path().join("Pets.txt").exists());
    assert_eq!(titles(&mut app), ["Untitled"]);
}

#[test]
fn a_window_that_closes_waits_for_the_file_the_person_chooses() {
    let mut app = TestApp::new(app());
    let folder = app.test_folder();
    write(&mut app, "Dogs");
    app.window(0).close();
    button(&mut app, "Save…");
    // The draft is written meanwhile, and nothing is asked for that.
    app.advance(PAUSE);
    app.expect_none(Role::AlertDialog, "Keep this before you close it?");
    app.answer_file_chooser([folder.path().join("Pets.note")]);
    app.settle();
    assert_eq!(app.windows(), 1, "it was not saved");
    app.window(0).close();
    button(&mut app, "Save…");
    app.answer_file_chooser([folder.path().join("Pets.letter")]);
    app.settle();
    assert_eq!(app.windows(), 0);
    assert_eq!(std::fs::read(folder.path().join("Pets.letter")).unwrap(), b"Dogs");
}

#[test]
fn what_cannot_be_a_version_is_lost_only_once_the_person_knows() {
    for (ours, press_first) in [(true, "Keep mine"), (false, "Use the other")] {
        let mut app = TestApp::new(app());
        let trip = app.open_document("Trip.letter", "Dear lake");
        write(&mut app, "!");
        trip.write("Dear river");
        app.settle();
        assert!(!all(&mut app).contains(LOST), "it would be a version");
        app.keep_no_versions();
        button(&mut app, press_first);
        assert_eq!(trip.bytes(), b"Dear river");
        assert_eq!(app.window(0).document_bytes(), b"Dear lake!");
        says(&mut app, "Earlier versions are off in Settings.");
        says(&mut app, LOST);
        button(&mut app, press_first);
        let kept: &[u8] = if ours { b"Dear lake!" } else { b"Dear river" };
        assert_eq!(trip.bytes(), kept);
        assert_eq!(app.window(0).document_bytes(), kept);
    }

    let mut app = TestApp::new(app());
    let script = app.open_document("backup.letter", "#!cp");
    write(&mut app, " -a");
    app.keep_no_versions();
    app.window(0).close();
    says(&mut app, "What you leave out stays under Earlier versions.");
    button(&mut app, "Don't save");
    says(&mut app, LOST);
    button(&mut app, "Don't save");
    assert_eq!(app.windows(), 0);
    assert_eq!(script.bytes(), b"#!cp");
}

#[test]
fn what_a_restored_version_replaces_is_a_version_itself() {
    let mut app = TestApp::new(app());
    let trip = app.open_document("Trip.letter", b"Dear \xff lake");
    write(&mut app, "!");
    press(&mut app, "Ctrl+S");
    write(&mut app, "?");
    app.advance(PAUSE);
    app.run(Shell::Revert);
    app.settle();
    button(&mut app, "Older");
    says(&mut app, "kept when you opened it");
    button(&mut app, "Restore this one");
    says(&mut app, "Some of it could not be read. It is saved only when you press Save.");
    app.advance(PAUSE);
    assert_eq!(trip.bytes(), "Dear \u{fffd} lake!?".as_bytes());
    app.run(Shell::Revert);
    app.settle();
    says(&mut app, "what was left out");
}

#[test]
fn a_file_renamed_during_a_write_has_all_of_it() {
    let mut app = TestApp::new(app());
    let trip = app.open_document("Trip.letter", "Dear lake");
    write(&mut app, "<slow>");
    app.window(0).press_title();
    app.type_text("Lake");
    app.press("Ctrl+S");
    app.press("Enter");
    app.settle();
    say(&mut app, "!");
    app.advance(PAUSE);
    assert!(!trip.path().exists());
    let renamed = trip.path().with_file_name("Lake.letter");
    assert_eq!(std::fs::read(renamed).unwrap(), b"Dear lake<slow>!");
    assert_eq!(app.window(0).doc_state(), DocState::Saved);
}

#[test]
fn a_file_moved_to_another_drive_is_the_documents_own_still() {
    let mut app = TestApp::new(app());
    let trip = app.open_document("Trip.letter", "Dear lake");
    let was = FileRef::at(trip.path()).stamp().unwrap();
    // A copy on another drive has a time and a number of its own.
    let drive = app.test_folder();
    let there = drive.path().join("Trip.letter");
    std::fs::write(&there, "Dear lake").unwrap();
    std::fs::remove_file(trip.path()).unwrap();
    let file = FileRef::at(&there);
    let stamps = Some((was, file.stamp().unwrap()));
    app.run(Shell::Moved(Ok(Moved { file, stamps })));
    write(&mut app, "!");
    app.advance(PAUSE);
    assert_eq!(std::fs::read(&there).unwrap(), b"Dear lake!");
    assert_eq!(app.window(0).doc_state(), DocState::Saved);
}

#[test]
fn a_name_with_a_dot_in_it_keeps_the_files_kind() {
    let mut app = TestApp::new(app());
    let trip = app.open_document("Trip.letter", "Dear lake");
    app.window(0).press_title();
    press(&mut app, "Ctrl+A");
    app.type_text("Plan v1.2");
    press(&mut app, "Enter");
    assert_eq!(titles(&mut app), ["Plan v1.2.letter"]);
    assert!(trip.path().with_file_name("Plan v1.2.letter").exists());
    app.window(0).press_title();
    press(&mut app, "Ctrl+A");
    app.type_text("Plan.txt");
    press(&mut app, "Enter");
    assert_eq!(titles(&mut app), ["Plan.txt"], "the app knows that kind");
}

#[test]
fn a_change_that_cannot_be_read_can_be_used_once_it_can() {
    let mut app = TestApp::new(app());
    let trip = app.open_document("Trip.letter", "Dear lake");
    write(&mut app, "!");
    trip.write("broken");
    app.settle();
    app.expect(Role::Button, "Keep mine");
    app.expect_none(Role::Button, "Use the other");
    trip.write("Dear river");
    app.settle();
    button(&mut app, "Use the other");
    assert_eq!(app.window(0).document_bytes(), b"Dear river");
}

#[test]
fn a_draft_that_the_file_holds_already_is_no_conflict() {
    let mut app = TestApp::new(app());
    let script = app.open_document("backup.letter", "#!cp");
    write(&mut app, " -a");
    app.advance(PAUSE);
    // The app ended after the file was written and before the draft went.
    script.write("#!cp -a");
    let mut app = app.restarted(Ending::Crash, self::app());
    assert_eq!(app.window(0).document_bytes(), b"#!cp -a");
    assert_eq!(app.window(0).doc_state(), DocState::Saved);
    assert_eq!(app.windows(), 1);
}

#[test]
fn a_draft_that_cannot_be_read_is_said_as_its_file_opens() {
    let mut app = TestApp::new(app());
    let script = app.open_document("backup.letter", "#!cp");
    app.save_when_asked(false);
    app.run(Cmd::Put("broken".to_owned()));
    app.advance(PAUSE);
    let mut app = app.restarted(Ending::Crash, self::app());
    assert_eq!(app.window(0).document_bytes(), b"#!cp");
    says(&mut app, "What was not saved of it could not be read.");
    assert_eq!(script.bytes(), b"#!cp");
}

#[test]
fn a_document_in_a_sandbox_is_saved_by_itself_as_often_as_it_is_changed() {
    for words in ["Dear lake".to_owned(), "Dear lake ".repeat(120_000)] {
        let docd = StandIn::new(true);
        let theirs = docd.file("Trip.letter", words.as_bytes());
        let (mut app, served) = opened_with(&docd, &theirs);
        for time in 1..=3 {
            write(&mut app, "!");
            app.advance(PAUSE);
            docd.tells(&served, None);
            app.settle();
            assert_eq!(app.window(0).doc_state(), DocState::Saved);
            assert!(!all(&mut app).contains("another program"));
            assert!(holds(&theirs, &format!("{words}{}", "!".repeat(time))));
        }
        docd.starts_again();
        app.settle();
        write(&mut app, "?");
        app.advance(PAUSE);
        assert!(holds(&theirs, &format!("{words}!!!?")));
        assert_eq!(app.window(0).doc_state(), DocState::Saved);
    }
}

#[test]
fn a_file_that_may_not_last_leaves_the_draft_until_it_is_written_again() {
    let docd = StandIn::new(true);
    let theirs = docd.file("Trip.letter", b"Dear lake");
    let (mut app, _) = opened_with(&docd, &theirs);
    docd.fails(Fails::Unsure);
    write(&mut app, "!");
    app.advance(PAUSE);
    assert_eq!(std::fs::read(&theirs).unwrap(), b"Dear lake!");
    assert_eq!(app.window(0).doc_state(), DocState::Edited);
    assert_eq!(app.never_saved().len(), 1, "the draft has it");
    // What is there is the document's own, and is written over.
    write(&mut app, "?");
    app.advance(Duration::from_secs(31));
    assert_eq!(std::fs::read(&theirs).unwrap(), b"Dear lake!?");
    assert_eq!(app.window(0).doc_state(), DocState::Saved);
    assert_eq!(app.never_saved(), []);
}

#[test]
fn the_draft_of_a_file_that_may_not_last_outlives_the_app_until_the_file_is_written_again() {
    let docd = StandIn::new(true);
    let theirs = docd.file("Trip.letter", b"Dear lake");
    let (mut app, _) = opened_with(&docd, &theirs);
    docd.fails(Fails::Unsure);
    write(&mut app, "!");
    app.advance(PAUSE);
    for _ in 0..2 {
        // The file holds the same, for as long as it lasts.
        assert_eq!(std::fs::read(&theirs).unwrap(), b"Dear lake!");
        app = app.restarted(Ending::Crash, self::app());
        assert_eq!(app.window(0).document_bytes(), b"Dear lake!");
        assert_eq!(app.window(0).doc_state(), DocState::Edited);
        assert_eq!(app.never_saved().len(), 1);
        app.advance(RAN);
    }
    press(&mut app, "Ctrl+S");
    assert_eq!(app.window(0).doc_state(), DocState::Saved);
    assert_eq!(app.never_saved(), []);
}

#[test]
fn what_another_program_writes_while_docd_saves_stays_until_the_person_chose() {
    let docd = StandIn::new(true);
    let theirs = docd.file("Trip.letter", b"Dear lake");
    let (mut app, _) = opened_with(&docd, &theirs);
    docd.fails(Fails::Late(b"Dear river"));
    write(&mut app, "!");
    app.advance(PAUSE);
    assert_eq!(app.window(0).doc_state(), DocState::Conflict);
    assert_eq!(std::fs::read(&theirs).unwrap(), b"Dear river");
    button(&mut app, "Use the other");
    assert_eq!(app.window(0).document_bytes(), b"Dear river");
    write(&mut app, "!");
    app.advance(PAUSE);
    assert_eq!(std::fs::read(&theirs).unwrap(), b"Dear river!");
}

#[test]
fn save_writes_a_file_that_is_gone_where_it_was() {
    for closes in [false, true] {
        let mut app = TestApp::new(app());
        let trip = app.open_document("Trip.letter", "Dear lake");
        trip.remove();
        app.settle();
        write(&mut app, "!");
        app.advance(PAUSE);
        assert!(!trip.path().exists(), "nobody asked for it");
        if closes {
            app.window(0).close();
            button(&mut app, "Save");
            assert_eq!(app.windows(), 0);
        } else {
            press(&mut app, "Ctrl+S");
            assert_eq!(app.window(0).doc_state(), DocState::Saved);
        }
        assert_eq!(trip.bytes(), b"Dear lake!");
    }
}

#[test]
fn a_file_that_is_gone_does_not_come_back_for_a_client() {
    let mut app = TestApp::new(app());
    let trip = app.open_document("Trip.letter", "Dear lake");
    trip.remove();
    app.settle();
    write(&mut app, "!");
    app.send_as(Shell::Save, Origin::client("Terminal"));
    app.settle();
    assert_eq!(app.window(0).doc_state(), DocState::Edited);
    assert!(!trip.path().exists());
    // After a restart the document has no stamp of the file to tell by.
    let mut app = app.restarted(Ending::Crash, self::app());
    assert_eq!(app.window(0).document_bytes(), b"Dear lake!");
    app.send_as(Shell::Save, Origin::client("Terminal"));
    app.settle();
    assert!(!trip.path().exists());
    press(&mut app, "Ctrl+S");
    assert_eq!(trip.bytes(), b"Dear lake!");
}

#[test]
fn save_asks_where_to_for_a_file_that_is_gone_and_could_only_be_read() {
    let mut app = TestApp::new(app());
    let trip = app.open_document("Trip.note", "Dear lake");
    trip.remove();
    app.settle();
    write(&mut app, "!");
    press(&mut app, "Ctrl+S");
    assert_eq!(app.open_dialog(), Some(DialogKind::FileChooser));
    let there = trip.path().with_file_name("Lake.letter");
    app.answer_file_chooser([&there]);
    app.settle();
    assert_eq!(std::fs::read(&there).unwrap(), b"Dear lake!");
}

#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "without docd only Linux says where a file went")]
fn save_asks_where_to_for_a_file_in_the_trash() {
    for closes in [false, true] {
        let mut app = TestApp::new(app());
        let trip = app.open_document("Trip.letter", "Dear lake");
        let thrown_away = trip.path().with_file_name(".local/share/Trash/files/Trip.letter");
        std::fs::create_dir_all(thrown_away.parent().unwrap()).unwrap();
        std::fs::rename(trip.path(), &thrown_away).unwrap();
        app.settle();
        write(&mut app, "!");
        if closes {
            app.window(0).close();
            button(&mut app, "Save…");
        } else {
            press(&mut app, "Ctrl+S");
        }
        assert_eq!(app.open_dialog(), Some(DialogKind::FileChooser));
        let there = trip.path().with_file_name("Lake.letter");
        app.answer_file_chooser([&there]);
        app.settle();
        assert_eq!(std::fs::read(&there).unwrap(), b"Dear lake!");
        assert_eq!(std::fs::read(&thrown_away).unwrap(), b"Dear lake");
        assert_eq!(app.windows(), usize::from(!closes));
    }
}

#[test]
fn what_another_program_wrote_is_a_version_once_undo_takes_it_out() {
    for edited in [false, true] {
        let mut app = TestApp::new(app());
        let trip = app.open_document("Trip.letter", "Dear lake");
        write(&mut app, "!");
        app.advance(PAUSE);
        assert_eq!(trip.bytes(), b"Dear lake!");
        if edited {
            write(&mut app, "?");
        }
        trip.write("Dear river");
        app.settle();
        if edited {
            button(&mut app, "Use the other");
        }
        assert_eq!(app.window(0).document_bytes(), b"Dear river");
        press(&mut app, "Ctrl+Z");
        app.advance(PAUSE);
        assert_eq!(trip.bytes(), if edited { b"Dear lake!?".as_slice() } else { b"Dear lake!" });
        assert!(app.versions_of(&trip).contains(&b"Dear river".to_vec()));
    }
}

#[test]
fn keep_mine_writes_over_nothing_that_the_person_did_not_see() {
    let mut app = TestApp::new(app());
    let trip = app.open_document("Trip.letter", "Dear lake");
    write(&mut app, "<nowhere>");
    trip.write("Dear river");
    app.settle();
    button(&mut app, "Keep mine");
    assert_eq!(trip.bytes(), b"Dear river", "the disk is full");
    app.run(Cmd::Put("Dear <slow>lake".to_owned()));
    // It is tried again after a while. As that is under way, which the copy
    // beside the file shows, another program writes the file once more.
    let path = trip.path().to_owned();
    let other = std::thread::spawn(move || {
        let begun = std::time::Instant::now();
        while begun.elapsed() < Duration::from_secs(60) {
            let names = std::fs::read_dir(path.parent().unwrap()).unwrap();
            let is_copy = |name: OsString| name.to_string_lossy().starts_with(".Trip");
            if names.flatten().any(|entry| is_copy(entry.file_name())) {
                return std::fs::write(&path, "Dear sea").is_ok();
            }
        }
        false
    });
    app.advance(Duration::from_secs(31));
    assert!(other.join().unwrap(), "nothing was tried");
    app.settle();
    assert_eq!(trip.bytes(), b"Dear sea");
    assert_eq!(app.window(0).doc_state(), DocState::Conflict);
    button(&mut app, "Keep mine");
    assert_eq!(trip.bytes(), b"Dear <slow>lake");
}

#[test]
fn undo_takes_back_whether_all_of_the_file_was_read() {
    const LOSSY: &str = "Some of it could not be read. It is saved only when you press Save.";
    let mut app = TestApp::new(app());
    let trip = app.open_document("Trip.letter", b"Dear \xff lake");
    says(&mut app, LOSSY);
    trip.write("Dear river");
    app.settle();
    assert!(!all(&mut app).contains(LOSSY));
    press(&mut app, "Ctrl+Z");
    says(&mut app, LOSSY);
    app.advance(PAUSE);
    assert_eq!(trip.bytes(), b"Dear river", "it waits for the person");
    app.press("Ctrl+Shift+Z");
    app.settle();
    assert!(!all(&mut app).contains(LOSSY));
    write(&mut app, "!");
    app.advance(PAUSE);
    assert_eq!(trip.bytes(), b"Dear river!");
}

#[test]
fn what_was_typed_before_the_clock_was_set_back_is_saved_after_the_same_pause() {
    let mut app = TestApp::new(app());
    let trip = app.open_document("Trip.letter", "Dear lake");
    write(&mut app, "!");
    app.set_now("2020-01-01T00:00:00Z".parse().unwrap());
    app.advance(PAUSE);
    assert_eq!(trip.bytes(), b"Dear lake!");
    assert_eq!(app.window(0).doc_state(), DocState::Saved);
}

#[test]
fn a_draft_from_before_the_last_write_of_a_large_file_is_no_conflict() {
    let words = format!("#!{}", "Dear lake ".repeat(1_700_000));
    let mut app = TestApp::new(app());
    let script = app.open_document("backup.letter", &words);
    write(&mut app, "!");
    app.advance(PAUSE);
    let drafts = Drafts::of(&crate::context::folders().unwrap().data);
    let draft = drafts.all().remove(0);
    let (about, letter) = (draft.about(), draft.read::<Letter>().unwrap().0);
    press(&mut app, "Ctrl+S");
    assert_eq!(drafts.all().len(), 0);
    // As if the app had ended before the draft was gone.
    draft.write(&letter, &about).unwrap();
    draft.is_written_as(FileRef::at(script.path()).stamp().unwrap().keep());
    let mut app = app.restarted(Ending::Crash, self::app());
    assert_eq!(app.windows(), 1);
    assert_eq!(app.window(0).doc_state(), DocState::Saved);
    assert!(holds(script.path(), &format!("{words}!")));
    assert_eq!(drafts.all().len(), 0);
}

#[test]
fn a_draft_comes_back_whatever_is_left_of_the_words_about_it() {
    let mut app = TestApp::new(app());
    let script = app.open_document("backup.letter", "#!cp");
    write(&mut app, " notes");
    app.advance(PAUSE);
    let data = crate::context::folders().unwrap().data;
    let id = Drafts::of(&data).all().remove(0).id().to_owned();
    let about = data.join(OWN).join("drafts").join(id).join("about.toml");
    let whole = std::fs::read_to_string(&about).unwrap();
    let mut odd = vec![String::new(), "\0".into(), "stamp = 4".into()];
    // Cut off where a line ends, and in the middle of one.
    for (end, _) in whole.match_indices('\n') {
        odd.extend([whole[..end].to_owned(), whole[..end - 1].to_owned()]);
    }
    for (line, name) in whole.lines().filter_map(|line| Some((line, line.split_once(" = ")?.0))) {
        let values = ["\"\"", "\"../../plan.md\"", "0", "4294967295", "-1", "{}", "[[]]", "true"];
        odd.extend(values.map(|value| whole.replace(line, &format!("{name} = {value}"))));
        odd.push(whole.replace(&format!("{line}\n"), ""));
    }
    for odd in odd {
        std::fs::write(&about, &odd).unwrap();
        app = app.restarted(Ending::Crash, self::app());
        assert_eq!(app.window(0).document_bytes(), b"#!cp notes", "{odd}");
        assert_eq!(script.bytes(), b"#!cp", "{odd}");
        assert_eq!(Drafts::of(&data).all().len(), 1, "{odd}");
        app.advance(RAN);
    }
}
