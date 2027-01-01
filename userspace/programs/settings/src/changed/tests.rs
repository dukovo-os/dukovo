// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the list says of changes from each side, and what goes back.

use std::time::Duration;

use serde_json::json;
use settings_file::lately::{Lately, note};

use super::*;
use crate::computer::Outcome;
use crate::store::tests::{Running, another_sets, set};
use crate::tests::Folder;
use crate::whole::{Changing, with_now};

const SIZE: Key = Key::Desktop("taskbar.size");
const HIDE: Key = Key::Desktop("taskbar.hide");
const FAVORITES: Key = Key::Files("sidebar.favorites");

/// Longer than whoever changed a file has to note it.
const LATER: Duration = Duration::from_secs(4);

/// Each line as `WHO: TITLE: WORDS`, the newest first, without the marks that
/// keep the direction of each value apart.
fn said(running: &Running) -> Vec<String> {
    let line = |line: &Line| {
        let what = line.what.iter();
        let what = what.map(|what| [&what.title, &what.words].map(Text::in_english).join(": "));
        format!("{}: {}", line.who.in_english(), what.collect::<Vec<_>>().join(", "))
    };
    let marks = ['\u{2068}', '\u{2069}'];
    lines(&running.store.get()).iter().map(|its| line(its).replace(marks, "")).collect()
}

/// What the desktop, an editor or a script wrote and did not note is nobody's,
/// also right after a change of the person's.
#[test]
fn a_change_that_nobody_noted_has_no_name() {
    let folder = Folder::with("", "");
    let mut running = Running::on(&folder);
    running.run(set(HIDE, json!(true)));
    running.app.settle();
    another_sets(&folder, SIZE, &json!(48));
    running.run(StoreCommand::Reread);
    running.app.settle();
    let person = "You: Hide it until I need it: off to on";
    assert_eq!(said(&running), [person], "whoever did it has a moment to say so");
    running.app.advance(LATER);
    assert_eq!(said(&running), ["Not known: Size: 40 to 48", person]);
    let line = lines(&running.store.get()).remove(0);
    assert!(line.client.is_none() && line.can_go_back);
    assert_eq!(line.what[0].page, Some("taskbar"));
}

/// A program that writes the file and then notes it is not made nobody by
/// whoever saw the file first.
#[test]
fn a_change_that_is_noted_within_a_moment_is_whose_it_is() {
    let folder = Folder::with("", "");
    let mut running = Running::on(&folder);
    another_sets(&folder, SIZE, &json!(48));
    running.run(StoreCommand::Reread);
    running.app.settle();
    let after = std::fs::read_to_string(&folder.files().desktop.1).unwrap();
    let app = Who::App("org.example.desk".into());
    note(folder.path(), "desktop.json", &app, crate::change::now(), None, &after).unwrap();
    running.app.advance(LATER);
    assert_eq!(said(&running), ["org.example.desk: Size: 40 to 48"]);
}

/// What was changed while no Settings ran is found by the note that the
/// setting has.
#[test]
fn a_setting_with_a_note_that_was_changed_meanwhile_is_found_at_the_start() {
    let folder = Folder::with("", "");
    let mut running = Running::on(&folder);
    running.run(set(SIZE, json!(48)));
    running.app.advance(LATER);
    drop(running);
    another_sets(&folder, SIZE, &json!(60));
    let mut running = Running::on(&folder);
    running.app.advance(LATER);
    assert_eq!(said(&running), ["Not known: Size: 48 to 60", "You: Size: 40 to 48"]);
}

#[test]
fn put_back_gives_what_it_was_and_leaves_what_somebody_changed_since() {
    let folder = Folder::with("", "");
    let mut running = Running::on(&folder);
    running.run(set(HIDE, json!(true)));
    running.app.settle();
    running.run(set(SIZE, json!(48)));
    running.app.settle();
    let hidden = lines(&running.store.get()).remove(1);
    assert!(hidden.can_go_back);
    running.run(hidden.put_back());
    running.app.settle();
    assert_eq!(folder.has(HIDE), None);
    assert_eq!(folder.has(SIZE), Some(json!(48)));
    // It is a change too, and can go back in turn.
    assert_eq!(said(&running)[0], "You: Hide it until I need it: on to off");

    let size = lines(&running.store.get()).remove(1);
    assert_eq!(size.what[0].title.in_english(), "Size");
    another_sets(&folder, SIZE, &json!(60));
    running.run(size.put_back());
    running.app.settle();
    assert_eq!(folder.has(SIZE), Some(json!(60)));
    let why = running.store.get().trouble().map(Text::in_english);
    assert_eq!(why.as_deref(), Some("One setting was changed since and stays as it is."));
    assert!(
        !lines(&running.store.get())
            .iter()
            .any(|line| line.number == size.number && line.can_go_back)
    );
}

/// A list of the page's own has no words for what it is, and the line says
/// where it was changed.
#[test]
fn what_no_words_say_is_said_to_be_changed() {
    let folder = Folder::with("", "");
    let mut running = Running::on(&folder);
    another_sets(&folder, FAVORITES, &json!([]));
    running.run(StoreCommand::Reread);
    running.app.settle();
    running.app.advance(LATER);
    let line = lines(&running.store.get()).remove(0);
    assert_eq!(
        (line.what[0].page, line.what[0].words.in_english()),
        (Some("atlas"), "changed".into())
    );
}

/// What an administrator's yes changed is there with its page's words, and is
/// put back on that page alone.
#[test]
fn a_setting_of_the_computer_is_said_with_the_administrator_who_allowed_it() {
    let folder = Folder::with("", "");
    let computer = folder.files().computer;
    std::fs::create_dir_all(computer.localtime.parent().unwrap()).unwrap();
    let _ = std::fs::remove_file(&computer.localtime);
    std::os::unix::fs::symlink("/usr/share/zoneinfo/Europe/Berlin", &computer.localtime).unwrap();
    let mut running = Running::on(&folder);
    let sets = |key: &str, to: &str| [(key.to_owned(), to.to_owned())];
    // Nobody of the test's computer has an account, so nobody administers it.
    let zone = Changing::by_administrator(&running.store.get(), sets("time.zone", "Asia/Tokyo"));
    assert_eq!(zone.made_by(|| Outcome::Canceled), Outcome::Canceled);
    assert!(Lately::read(folder.path()).unwrap().notes().is_empty(), "nothing was changed");
    assert_eq!(zone.made_by(|| Outcome::Done), Outcome::Done);
    let person = Who::Administrator { is_person: true };
    let lid = with_now(&running.store.get(), sets("power.lid-close", "lock"));
    Changing::new(&running.store.get(), person, lid).note();
    running.run(StoreCommand::Reread);
    running.app.settle();
    let said = said(&running);
    assert_eq!(said[1], "An administrator: Time zone: Europe/Berlin to Asia/Tokyo");
    assert!(said[0].starts_with("You, as administrator: "), "{said:?}");
    let lines = lines(&running.store.get());
    assert!(lines.iter().all(|line| !line.can_go_back && line.icon == "shield"));
    assert_eq!(lines[1].what[0].page, Some("date-and-time"));
}
