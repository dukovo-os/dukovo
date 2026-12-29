// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A key, a menu and an answer act on the files that the person sees
//! chosen, whatever else goes on in the window.

use dukui::clipboard::ClipboardData;
use file_kit::menus::Does;
use file_kit::work::Docd;
use file_work::archive::{Format, Pack};
use file_work::ask::{Answer, Ask, Back, Doing, Work};
use file_work::plan::{Act, Item};
use file_work::said::{Left, Why};
use file_work::testing::done;

use super::*;
use crate::commands::AtlasCommand;
use crate::questions::{Question, SharesEnded};

/// What docd is asked to do next, and with which paths.
fn work(docd: &Played) -> (Act, Vec<String>) {
    loop {
        if let Ask::Do(Work { act, items, .. }) = docd.asked() {
            return (act, items.items.into_iter().map(|item| item.path).collect());
        }
    }
}

/// Whether docd was asked to do or to undo anything by now.
fn is_worked(docd: &Played) -> bool {
    let mut asked = iter::from_fn(|| docd.asked_yet());
    asked.any(|ask| matches!(ask, Ask::Do(_) | Ask::Undo { .. } | Ask::Redo { .. }))
}

/// Atlas with the letters at the left, `anna.txt` chosen, and the work at the
/// right, `budget.txt` chosen and in use.
fn two_halves(home: &Scratch) -> (TestApp, Played) {
    let docd = Played::new(home, |ask| match ask {
        Ask::Do(_) => vec![done(None, Vec::new())],
        _ => Vec::new(),
    });
    let common = home.common().served_by(Docd::new(docd.socket.clone()));
    let mut app = atlas_of(common, Where::Folder(home.path("documents/letters")));
    app.press("Ctrl+\\");
    app.press("Ctrl+L");
    app.type_text("~/documents/work");
    app.press("Enter");
    app.settle();
    app.click(Role::Row, "anna.txt");
    app.click(Role::Row, "budget.txt");
    (app, docd)
}

#[test]
fn a_menu_is_about_the_half_it_was_opened_in() {
    let home = home();
    let (mut app, docd) = two_halves(&home);
    app.right_click(Role::Row, "anna.txt");
    app.click(Role::MenuItem, "Move to the Trash");
    assert_eq!(work(&docd), (Act::Trash, vec![home.path("documents/letters/anna.txt")]));
}

#[test]
fn a_key_is_about_the_half_that_the_keyboard_is_in() {
    let home = home();
    let (mut app, docd) = two_halves(&home);
    for _ in 0..60 {
        if app.focused().is_some_and(|found| found.text() == "anna.txt") {
            break;
        }
        app.press("Tab");
    }
    assert_eq!(app.focused().unwrap().text(), "anna.txt");
    app.press("Delete");
    assert_eq!(work(&docd), (Act::Trash, vec![home.path("documents/letters/anna.txt")]));
}

#[test]
fn the_address_of_a_half_is_as_high_as_that_of_a_whole_window() {
    let home = home();
    let high = |app: &mut TestApp| app.find(Role::Button, "letters").place().unwrap()[3];
    let whole = high(&mut atlas(&home, "documents/letters"));
    let (mut app, _docd) = two_halves(&home);
    assert_eq!(high(&mut app), whole);
}

#[test]
fn a_press_beside_the_rows_of_a_half_turns_to_it() {
    let home = home();
    home.write("music/song.flac", "la");
    let (mut app, docd) = two_halves(&home);
    app.set_clipboard(&ClipboardData::files([FileRef::at(home.path("music/song.flac"))]));
    app.right_click(Role::Table, "letters");
    app.click(Role::MenuItem, "Paste");
    app.settle();
    loop {
        if let Ask::Do(Work { items, .. }) = docd.asked() {
            let to = home.path("documents/letters/song.flac");
            assert_eq!(items.items[0].to, Some(to));
            return;
        }
    }
}

/// Atlas at the letters, `anna.txt` chosen, after a copy of `song.flac` into
/// them that docd has ended and whose file is yet to show.
fn while_a_copy_comes(home: &Scratch) -> (TestApp, Played) {
    home.write("music/song.flac", "la");
    let docd = Played::new(home, |ask| match ask {
        Ask::Do(Work { act: Act::Copy, items, .. }) => {
            vec![done(Some(1), vec![items.items[0].to.clone().unwrap()])]
        }
        Ask::Do(_) => vec![done(None, Vec::new())],
        _ => Vec::new(),
    });
    let common = home.common().served_by(Docd::new(docd.socket.clone()));
    let mut app = atlas_of(common, Where::Folder(home.path("documents/letters")));
    app.set_clipboard(&ClipboardData::files([FileRef::at(home.path("music/song.flac"))]));
    app.click(Role::Row, "anna.txt");
    app.press("Ctrl+V");
    app.settle();
    assert_eq!(work(&docd).0, Act::Copy);
    (app, docd)
}

/// Has the copy come into the letters.
fn comes(app: &mut TestApp, home: &Scratch) {
    home.write("documents/letters/song.flac", "la");
    let begun = Instant::now();
    while !app.has(Role::Row, "song.flac") {
        assert!(begun.elapsed() < PATIENCE, "the copy does not show");
        thread::sleep(Duration::from_millis(10));
        app.settle();
    }
}

/// Has the copy come while something is open in front of the letters. Their
/// rows cannot be asked for it then, so it is given its time.
fn comes_behind(app: &mut TestApp, home: &Scratch) {
    home.write("documents/letters/song.flac", "la");
    for _ in 0..50 {
        thread::sleep(Duration::from_millis(10));
        app.settle();
    }
}

#[test]
fn a_question_is_about_what_was_chosen_when_it_was_asked() {
    let home = home();
    let (mut app, docd) = while_a_copy_comes(&home);
    app.press("Shift+Delete");
    app.expect(Role::Button, "Keep it");
    comes_behind(&mut app, &home);
    app.click(Role::Button, "Delete for good");
    assert_eq!(work(&docd), (Act::Delete, vec![home.path("documents/letters/anna.txt")]));
}

#[test]
fn an_open_menu_is_about_what_was_chosen_when_it_opened() {
    let home = home();
    let (mut app, docd) = while_a_copy_comes(&home);
    app.right_click(Role::Row, "anna.txt");
    comes_behind(&mut app, &home);
    app.click(Role::MenuItem, "Move to the Trash");
    assert_eq!(work(&docd), (Act::Trash, vec![home.path("documents/letters/anna.txt")]));
}

#[test]
fn a_folder_is_chosen_for_what_was_chosen_when_it_was_asked_for() {
    let home = home();
    let (mut app, docd) = while_a_copy_comes(&home);
    app.run(AtlasCommand::Key(Does::MoveTo));
    comes_behind(&mut app, &home);
    app.answer_file_chooser([home.path("documents/work")]);
    app.settle();
    assert_eq!(work(&docd), (Act::Move, vec![home.path("documents/letters/anna.txt")]));
}

#[test]
fn what_arrives_leaves_a_choice_alone_that_was_made_since() {
    let home = home();
    let (mut app, docd) = while_a_copy_comes(&home);
    app.click(Role::Row, "ben.txt");
    comes(&mut app, &home);
    app.press("Delete");
    assert_eq!(work(&docd), (Act::Trash, vec![home.path("documents/letters/ben.txt")]));
}

#[test]
fn what_arrives_is_chosen_where_nothing_was_since() {
    let home = home();
    let (mut app, docd) = while_a_copy_comes(&home);
    comes(&mut app, &home);
    app.press("Delete");
    assert_eq!(work(&docd), (Act::Trash, vec![home.path("documents/letters/song.flac")]));
}

/// Atlas at the letters, `anna.txt` chosen, after a move that can be undone.
fn with_something_to_undo(home: &Scratch) -> (TestApp, Played) {
    let moved = Doing::of(&Act::Move, &[file_work::plan::Item::new("/users/dana/old.txt")]);
    let docd = Played::new(home, move |ask| match ask {
        Ask::Back => {
            let undo = Some(Doing { id: 9, ..moved.clone() });
            vec![Answer::Back(Box::new(Back { undo, redo: None }))]
        }
        Ask::Do(_) | Ask::Undo { .. } => vec![done(None, Vec::new())],
        _ => Vec::new(),
    });
    let common = home.common().served_by(Docd::new(docd.socket.clone()));
    let mut app = atlas_of(common, Where::Folder(home.path("documents/letters")));
    app.click(Role::Row, "anna.txt");
    (app, docd)
}

/// Every key that does something with files, or with which are chosen.
const FILE_KEYS: [&str; 17] = [
    "Ctrl+Z",
    "Ctrl+Y",
    "Ctrl+Shift+Z",
    "Ctrl+D",
    "Ctrl+X",
    "Ctrl+V",
    "Ctrl+Shift+N",
    "Ctrl+Shift+C",
    "Ctrl+Shift+I",
    "Ctrl+Shift+S",
    "Ctrl+Enter",
    "Shift+Enter",
    "Alt+Enter",
    "Shift+Delete",
    "Delete",
    "F2",
    "Ctrl+A",
];

#[test]
fn undo_is_the_text_s_while_one_is_typed() {
    let home = home();
    let (mut app, docd) = with_something_to_undo(&home);
    // The keys work in the files.
    app.press("Ctrl+Z");
    while !matches!(docd.asked(), Ask::Undo { act: 9 }) {}
    for field in ["Ctrl+F", "Ctrl+L"] {
        app.press(field);
        app.press("Ctrl+Z");
        app.type_text("ab");
        let typed = app.focused().unwrap().value();
        app.press("Ctrl+Z");
        assert_ne!(app.focused().unwrap().value(), typed, "{field}");
        app.press("Ctrl+Z");
        app.press("Ctrl+Z");
        app.settle();
        assert!(!is_worked(&docd), "{field}");
    }
}

#[test]
fn no_key_does_anything_with_files_while_a_text_is_typed() {
    let home = home();
    let (mut app, docd) = with_something_to_undo(&home);
    for key in FILE_KEYS {
        app.press("Ctrl+L");
        app.press(key);
        app.settle();
        assert!(!is_worked(&docd), "{key}");
        assert_eq!(app.windows(), 1, "{key}");
        // Enter with any key held ends what is typed here.
        if !key.ends_with("Enter") {
            app.type_text("q");
            assert!(app.focused().unwrap().value().contains('q'), "{key}: it is still typed in");
        }
        app.press("Escape");
    }
}

/// Has Tab go on until the keyboard is in the sidebar, and the arrows from its
/// top down until it is on `row`.
fn walk_to(app: &mut TestApp, row: &str) {
    for _ in 0..60 {
        let at = app.focused().map_or_else(String::new, |found| found.text());
        // A favorite and its folder in the home have the same name, and so
        // has a button of the address.
        let rows = app.find(Role::Tree, "Places").items();
        let named = rows.iter().filter(|name| **name == at).count();
        // Before the first arrow it is on none of them.
        let is_there = app.find(Role::Tree, "Places").has_focus();
        if is_there || (0..named).any(|n| app.find_nth(Role::TreeItem, &at, n).has_focus()) {
            break;
        }
        app.press("Tab");
    }
    app.press("Home");
    for _ in 0..40 {
        if app.focused().is_some_and(|found| found.text() == row) {
            return;
        }
        app.press("Down");
    }
    panic!("the arrows do not come to {row}");
}

/// The folders of the letters, `anna.txt` chosen, with the keyboard in the
/// sidebar on the favorite `Music`.
fn on_a_favorite(home: &Scratch) -> (TestApp, Played) {
    let music = home.path("music");
    let kept = format!(r#"{{"sidebar": {{"favorites": [{{"path": "{music}"}}]}}}}"#);
    home.write(settings_file::files::PERSONAL, &kept);
    let (mut app, docd) = with_something_to_undo(home);
    walk_to(&mut app, "Music");
    app.settle();
    (app, docd)
}

/// How many rows of the sidebar are named `Music`: its own in the home, and
/// the favorite.
fn named_music(app: &mut TestApp) -> usize {
    app.find(Role::Tree, "Places").items().iter().filter(|row| *row == "Music").count()
}

#[test]
fn the_arrows_only_move_in_the_sidebar_and_enter_and_space_open() {
    for key in ["Enter", "Space"] {
        let home = home();
        let mut app = atlas(&home, "documents/letters");
        walk_to(&mut app, "Music");
        app.settle();
        assert_eq!(title(&mut app), "letters");
        assert!(app.find(Role::TreeItem, "Music").has_focus());
        app.press(key);
        app.settle();
        assert_eq!(title(&mut app), "Music", "{key}");
    }
}

#[test]
fn delete_in_the_sidebar_takes_the_favorite_out_and_no_file() {
    let home = home();
    let (mut app, docd) = on_a_favorite(&home);
    let rows = named_music(&mut app);
    app.press("Delete");
    app.settle();
    assert_eq!(named_music(&mut app), rows - 1);
    // On a row that is no favorite it does nothing.
    walk_to(&mut app, "Documents");
    app.press("Delete");
    app.settle();
    assert_eq!(named_music(&mut app), rows - 1);
    assert!(!is_worked(&docd));
}

#[test]
fn rename_in_the_sidebar_names_the_favorite() {
    let home = home();
    let (mut app, _) = on_a_favorite(&home);
    app.press("F2");
    app.settle();
    app.type_text("Songs");
    app.press("Enter");
    app.settle();
    app.expect(Role::TreeItem, "Songs");
    app.expect(Role::Row, "anna.txt");
}

#[test]
fn the_file_keys_do_nothing_in_the_sidebar() {
    let home = home();
    let (mut app, docd) = on_a_favorite(&home);
    let rows = named_music(&mut app);
    for key in FILE_KEYS.iter().filter(|key| !matches!(**key, "Delete" | "F2")) {
        // Undo and Redo are about what was done last, wherever that was.
        if key.ends_with(['Z', 'Y']) {
            continue;
        }
        app.press(key);
        app.settle();
        assert!(!is_worked(&docd), "{key}");
        assert_eq!(app.windows(), 1, "{key}");
        assert_eq!(named_music(&mut app), rows, "{key}");
        assert_eq!(app.focused().unwrap().text(), "Music", "{key}");
    }
}

#[test]
fn a_group_of_the_sidebar_stays_folded() {
    let home = home();
    let mut app = atlas(&home, "documents/letters");
    walk_to(&mut app, "Network");
    app.press("Left");
    app.settle();
    assert!(!app.find(Role::TreeItem, "Network").is_expanded());
}

#[test]
fn a_folder_that_was_named_stays_when_it_is_given_no_other_name() {
    let home = home();
    let docd = Played::new(&home, |ask| match ask {
        Ask::Do(Work { act: Act::MakeFolder, items, .. }) => {
            let to = items.items[0].to.clone().unwrap();
            fs::create_dir(&to).unwrap();
            vec![done(Some(7), vec![to])]
        }
        Ask::Do(_) | Ask::Undo { .. } => vec![done(None, Vec::new())],
        _ => Vec::new(),
    });
    let common = home.common().served_by(Docd::new(docd.socket.clone()));
    let mut app = atlas_of(common, Where::Folder(home.path("documents/letters")));
    let is_named = |app: &mut TestApp| app.has(Role::TextField, "Rename");
    app.press("Ctrl+Shift+N");
    wait_for(&mut app, "it is given no name", is_named);
    app.press("Enter");
    app.settle();
    assert_eq!(work(&docd).0, Act::MakeFolder);
    app.press("F2");
    wait_for(&mut app, "it has no field", is_named);
    app.press("Escape");
    app.settle();
    assert!(!is_worked(&docd));
}

/// Atlas at the folder `at`, and a docd that ends all that it is asked for.
fn served(home: &Scratch, at: &str) -> (TestApp, Played) {
    let docd = Played::new(home, |ask| match ask {
        Ask::Do(_) => vec![done(None, Vec::new())],
        _ => Vec::new(),
    });
    let common = home.common().served_by(Docd::new(docd.socket.clone()));
    (atlas_of(common, Where::Folder(home.path(at))), docd)
}

#[test]
fn files_dropped_on_the_trash_wait_for_the_question_that_the_person_wants() {
    let home = home();
    home.write(settings_file::files::PERSONAL, r#"{"ask_trash": true}"#);
    let (mut app, docd) = served(&home, "documents/letters");
    // A press beside the name of a row that is not chosen draws a frame.
    app.click(Role::Row, "anna.txt");
    app.advance(Duration::from_secs(1));
    app.drag((Role::Row, "anna.txt"), (Role::TreeItem, "Trash"));
    app.settle();
    app.expect(Role::AlertDialog, "Move “anna.txt” to the Trash?");
    assert!(!is_worked(&docd));
    app.click(Role::Button, "Move to Trash");
    assert_eq!(work(&docd), (Act::Trash, vec![home.path("documents/letters/anna.txt")]));
}

#[test]
fn several_new_names_are_asked_about_where_programs_look_for_one_of_them() {
    let home = home();
    let (mut app, docd) = served(&home, "");
    app.press("Ctrl+A");
    app.press("F2");
    app.type_text("x {n}");
    app.press("Enter");
    app.settle();
    app.expect(Role::AlertDialog, "Rename this folder?");
    assert!(!is_worked(&docd));
    app.click(Role::Button, "Rename it");
    let (act, paths) = work(&docd);
    assert_eq!(act, Act::Rename);
    assert_eq!(paths[..2], [home.path("documents"), home.path("music")]);
}

#[test]
fn all_of_the_kind_of_what_is_chosen_are_chosen() {
    let home = home();
    home.write("documents/letters/photo.jpg", "");
    let (mut app, _) = served(&home, "documents/letters");
    app.click(Role::Row, "anna.txt");
    app.run(AtlasCommand::Key(Does::SelectKind));
    app.settle();
    let is_chosen = ["anna.txt", "ben.txt", "photo.jpg", "old"]
        .map(|name| app.find(Role::Row, name).is_selected());
    assert_eq!(is_chosen, [true, true, false, false]);
}

#[test]
fn a_favorite_whose_folder_is_gone_is_dimmed() {
    let home = home();
    let (mut app, _) = on_a_favorite(&home);
    let looks = |app: &mut TestApp, name| {
        app.find_nth(Role::TreeItem, "Music", 0).snapshot(name);
    };
    // The ring of the keyboard is elsewhere. This is no double click with the
    // press before it.
    app.advance(Duration::from_secs(1));
    app.click(Role::Row, "anna.txt");
    looks(&mut app, "favorite");
    fs::remove_dir(home.path("music")).unwrap();
    // The home says that its own row went, and the favorite is looked at then.
    wait_for(&mut app, "the folder still shows", |app| named_music(app) == 1);
    app.settle();
    looks(&mut app, "favorite-gone");
}

#[test]
fn a_key_that_is_held_does_not_answer_what_it_asked() {
    let home = home();
    for n in 0..40 {
        home.folder(&format!("documents/many/n{n:02}"));
    }
    let (mut app, _) = served(&home, "documents/many");
    app.press("Ctrl+A");
    app.hold("Enter", 8);
    app.settle();
    app.expect(Role::Button, "Open them all");
}

#[test]
fn what_cannot_go_to_the_trash_is_offered_to_be_deleted_for_good() {
    let home = home();
    let path = home.path("documents/letters/anna.txt");
    let stays = path.clone();
    let docd = Played::new(&home, move |ask| match ask {
        Ask::Do(Work { act: Act::Trash, .. }) => {
            let Answer::Ended(mut end) = done(None, Vec::new()) else { return Vec::new() };
            (end.ended.done, end.ended.left) = (0, 1);
            let left = Left { path: stays.clone(), to: None, why: Why::NoTrash, entry: None };
            end.left = vec![left];
            vec![Answer::Ended(end)]
        }
        Ask::Do(_) => vec![done(None, Vec::new())],
        _ => Vec::new(),
    });
    let common = home.common().served_by(Docd::new(docd.socket.clone()));
    let mut app = atlas_of(common, Where::Folder(home.path("documents/letters")));
    app.click(Role::Row, "anna.txt");
    app.press("Delete");
    assert_eq!(work(&docd), (Act::Trash, vec![path.clone()]));
    app.settle();
    app.expect(Role::AlertDialog, "Delete anna.txt for good?");
    app.click(Role::Button, "Delete for good");
    assert_eq!(work(&docd), (Act::Delete, vec![path]));
}

#[test]
fn a_shared_folder_is_asked_about_before_it_goes_to_the_trash() {
    let home = home();
    let folder = home.path("documents/letters/old");
    let share = format!("[[share]]\nname = \"old\"\nfolder = \"{folder}\"\n");
    home.write(".others/shares.toml", &share);
    let (mut app, docd) = served(&home, "documents");
    app.click(Role::Row, "letters");
    app.press("Delete");
    app.settle();
    app.expect(Role::AlertDialog, "Stop sharing “old” on the network?");
    assert!(!is_worked(&docd));
    app.click(Role::Button, "Continue");
    assert_eq!(work(&docd), (Act::Trash, vec![home.path("documents/letters")]));
    // The same when it is packed and thrown away then.
    let pack =
        |throw| Act::Pack(Pack { format: Format::Zip, locked: false, password: None, throw });
    let items = [Item::new(home.path("documents/letters"))];
    let shares = home.path(".others/shares.toml");
    let ended = |act: &Act| SharesEnded::by(act, &items, shares.as_ref());
    let one = SharesEnded { first: "old".into(), count: 1, by_nfs: false };
    assert_eq!(ended(&pack(true)), Some(one));
    assert_eq!(ended(&pack(false)), None);
}

#[test]
fn a_question_that_comes_while_one_is_open_waits_for_its_answer() {
    let home = home();
    let (mut app, docd) = served(&home, "documents");
    app.click(Role::Row, "plan.txt");
    app.press("shift+Delete");
    app.settle();
    app.expect(Role::AlertDialog, "Delete plan.txt for good?");
    // Work that was asked for before tells now what it could not do.
    let letters = Item::new(home.path("documents/letters"));
    app.run(AtlasCommand::Ask(Question::NoTrash(vec![letters])));
    app.settle();
    app.expect(Role::AlertDialog, "Delete plan.txt for good?");
    app.click(Role::Button, "Delete for good");
    assert_eq!(work(&docd), (Act::Delete, vec![home.path("documents/plan.txt")]));
    app.settle();
    app.expect(Role::AlertDialog, "Delete letters for good?");
    app.click(Role::Button, "Delete for good");
    assert_eq!(work(&docd), (Act::Delete, vec![home.path("documents/letters")]));
}
