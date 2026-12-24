// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window, driven without a window server over files in a folder of its
//! own, which is the home of the person who looks. No docd answers but where
//! a test plays one, so that nothing here changes a file.

use std::path::Path;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant, SystemTime};
use std::{fs, thread};

use dukui::access::Role;
use dukui::layout::Vector;
use dukui::prelude::*;
use dukui::testing::{Modifiers, TestApp};
use file_kit::drives::{Drives, Room, Source};
use file_kit::places::Where;

use super::Atlas;
use crate::commands::AtlasCommand;
use crate::common::Common;
use crate::kept::Kept;
use crate::pane::Left;
use crate::scratch::{PATIENCE, Played, Scratch};

/// A home with a few folders and files.
fn home() -> Scratch {
    let home = Scratch::new();
    home.write("documents/letters/anna.txt", "Dear Anna");
    home.write("documents/letters/ben.txt", "Dear Ben");
    home.write("documents/letters/old/1999.txt", "Dear all");
    home.write("documents/plan.txt", "First");
    home.write("documents/work/budget.txt", "0");
    home.folder("music");
    home
}

/// Atlas at the folder `at` in `home`.
fn atlas(home: &Scratch, at: &str) -> TestApp {
    atlas_of(home.common(), Where::Folder(home.path(at)))
}

/// Atlas at `at`, for the person whom `common` is of.
fn atlas_of(common: Common, at: Where) -> TestApp {
    let app = App::new("org.dukovo.atlas.test")
        .model_with(move || common)
        .model_with(Kept::default)
        .window(move || Atlas::at(at.clone(), Left::default()).window());
    let mut app = TestApp::new(app);
    app.resize(1280, 760);
    app.settle();
    app
}

fn title(app: &mut TestApp) -> String {
    app.window(0).title().replace(['\u{2068}', '\u{2069}'], "")
}

/// Runs `app` until `is_there`, which takes its own time.
fn wait_for(app: &mut TestApp, what: &str, mut is_there: impl FnMut(&mut TestApp) -> bool) {
    let begun = Instant::now();
    while !is_there(app) {
        assert!(begun.elapsed() < PATIENCE, "{what}");
        thread::sleep(Duration::from_millis(10));
        app.settle();
    }
}

/// Whether the row `name` of the column `column` is chosen.
fn is_chosen(app: &mut TestApp, column: &str, name: &str) -> bool {
    app.within(Role::Group, column).find(Role::ListItem, name).is_selected()
}

#[test]
fn the_free_room_is_asked_for_again_whenever_a_file_comes_in_the_folder() {
    /// The folder with the files, and how many were in it when the room was
    /// asked for last.
    static LETTERS: OnceLock<String> = OnceLock::new();
    static SEEN: AtomicUsize = AtomicUsize::new(0);
    let room = |_: &Path| {
        let there = fs::read_dir(LETTERS.get()?).ok()?.count();
        SEEN.store(there, Ordering::Relaxed);
        Some(Room { free: 1, total: 2 })
    };
    let home = home();
    let letters = LETTERS.get_or_init(|| home.path("documents/letters"));
    let list = home.path("drives.json").into();
    let common = home.common().with_drives(Drives::from_source(Source { list, me: 0, room }));
    let mut app = atlas_of(common, Where::Folder(home.path("documents/letters")));
    app.expect(Role::Row, "anna.txt");
    // What asked as the window opened can account for the first ones, and
    // for no more.
    for (name, all) in ["carl.txt", "dora.txt", "emil.txt", "fay.txt"].iter().zip(4..) {
        fs::write(format!("{letters}/{name}"), "Dear").unwrap();
        wait_for(&mut app, name, |_| SEEN.load(Ordering::Relaxed) == all);
    }
}

#[test]
fn the_free_room_is_asked_for_again_whenever_somebody_looks_at_the_drives() {
    /// What another program left free, and what Atlas was told last.
    static FREE: AtomicU64 = AtomicU64::new(0);
    static TOLD: AtomicU64 = AtomicU64::new(0);
    let room = |_: &Path| {
        let free = FREE.load(Ordering::Relaxed);
        TOLD.store(free, Ordering::Relaxed);
        Some(Room { free, total: 100 })
    };
    let home = home();
    let list = home.path("drives.json").into();
    let common = home.common().with_drives(Drives::from_source(Source { list, me: 0, room }));
    let mut app = atlas_of(common, Where::Computer);
    app.run(AtlasCommand::OpenTab(Where::Computer));
    let mut told_after = |what, look: fn(&mut TestApp)| {
        // What asked before can account for the first answer, and for no more.
        for _ in 0..3 {
            let free = FREE.fetch_add(1, Ordering::Relaxed) + 1;
            look(&mut app);
            wait_for(&mut app, what, |_| TOLD.load(Ordering::Relaxed) == free);
        }
    };
    told_after("the drives in another tab", |app| app.press("ctrl+tab"));
    told_after("the properties of a drive", |app| {
        app.press("home");
        app.press("alt+enter");
        app.window(1);
        app.press("escape");
    });
    told_after("the person came back", TestApp::go_and_come_back);
}

/// A home with a folder "many", in which files made later have later names.
fn many() -> Scratch {
    let home = Scratch::new();
    for number in 0..200_u64 {
        let name = format!("many/{number:03}.txt");
        home.write(&name, "");
        let file = fs::File::options().write(true).open(home.path(&name)).unwrap();
        file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_hours(1 + number)).unwrap();
    }
    home
}

/// Whether the file `name` is the first that shows, below the names of the
/// columns.
fn is_first_in_sight(app: &mut TestApp, name: &str) -> bool {
    if !app.find(Role::Table, "").items().iter().any(|row| row == name) {
        return false;
    }
    let header = app.find(Role::ColumnHeader, "Name").place();
    let row = app.find(Role::Row, name).place();
    header.zip(row).is_some_and(|([_, header, _, height], [_, row, _, _])| {
        (0..2 * height).contains(&(row - header - height))
    })
}

#[test]
fn a_folder_that_is_put_in_another_order_shows_what_is_first_in_it() {
    let home = many();
    let mut app = atlas(&home, "many");
    app.expect(Role::Row, "000.txt");
    app.click(Role::ColumnHeader, "Changed");
    wait_for(&mut app, "the newest is not first", |app| is_first_in_sight(app, "199.txt"));
    // From another place in the list too.
    app.scroll(Role::Row, "190.txt", Vector::new(0.0, 2_000.0));
    assert!(!is_first_in_sight(&mut app, "199.txt"));
    app.click(Role::ColumnHeader, "Name");
    wait_for(&mut app, "the first name is not first", |app| is_first_in_sight(app, "000.txt"));
}

mod columns {
    use super::*;

    /// Atlas at the letters, in Columns.
    fn letters(home: &Scratch) -> TestApp {
        let mut app = atlas(home, "documents/letters");
        app.expect(Role::Row, "anna.txt");
        app.press("ctrl+9");
        app.settle();
        app
    }

    #[test]
    fn each_folder_on_the_way_has_one_with_the_next_folder_chosen() {
        let home = home();
        let mut app = letters(&home);
        assert!(is_chosen(&mut app, "Documents", "letters"));
        app.within(Role::Group, "Documents").expect(Role::ListItem, "plan.txt");
        app.within(Role::Group, "letters").expect(Role::ListItem, "anna.txt");
        assert_eq!(title(&mut app), "letters");
        app.check_accessibility();
    }

    #[test]
    fn a_folder_that_is_chosen_shows_what_is_in_it_and_the_place_stays() {
        let home = home();
        let mut app = letters(&home);
        app.click(Role::ListItem, "old");
        app.settle();
        app.within(Role::Group, "old").expect(Role::ListItem, "1999.txt");
        assert_eq!(title(&mut app), "letters");
        app.click(Role::ListItem, "ben.txt");
        app.settle();
        app.expect_none(Role::Group, "old");
        app.within(Role::Group, "ben.txt").find_containing(Role::Label, "Text document");
    }

    #[test]
    fn what_is_pressed_in_another_one_is_chosen_there_and_its_folder_is_the_place() {
        let home = home();
        let mut app = letters(&home);
        app.click(Role::ListItem, "work");
        app.settle();
        assert_eq!(title(&mut app), "Documents");
        assert!(is_chosen(&mut app, "Documents", "work"));
        app.within(Role::Group, "work").expect(Role::ListItem, "budget.txt");
        app.expect_none(Role::Group, "letters");
        // Back is at the letters, in Columns still.
        app.press("alt+left");
        app.settle();
        assert_eq!(title(&mut app), "letters");
        assert!(is_chosen(&mut app, "Documents", "letters"));
    }

    #[test]
    fn the_arrow_keys_go_into_the_chosen_folder_and_out_again() {
        let home = home();
        let mut app = letters(&home);
        app.press("left");
        app.settle();
        assert_eq!(title(&mut app), "Documents");
        assert!(is_chosen(&mut app, "Documents", "letters"));
        app.press("down");
        app.settle();
        assert!(is_chosen(&mut app, "Documents", "work"));
        app.press("right");
        app.settle();
        assert_eq!(title(&mut app), "work");
        assert!(is_chosen(&mut app, "work", "budget.txt"));
        // There is nothing in a file.
        app.press("right");
        app.settle();
        assert_eq!(title(&mut app), "work");
    }

    #[test]
    fn a_press_on_the_folder_that_is_chosen_there_already_turns_to_it_too() {
        let home = home();
        let mut app = letters(&home);
        app.click(Role::ListItem, "anna.txt");
        app.click(Role::ListItem, "letters");
        app.settle();
        assert_eq!(title(&mut app), "Documents");
        assert!(is_chosen(&mut app, "Documents", "letters"));
        app.within(Role::Group, "letters").expect(Role::ListItem, "anna.txt");
        assert!(!is_chosen(&mut app, "letters", "anna.txt"));
        // And so does the menu, which is about that folder.
        app.press("right");
        app.right_click(Role::ListItem, "letters");
        app.settle();
        assert_eq!(title(&mut app), "Documents");
    }

    #[test]
    fn a_press_beside_the_rows_of_another_one_turns_to_it_with_nothing_chosen() {
        let home = home();
        let mut app = letters(&home);
        let [left, top, width, height] =
            app.find(Role::Group, "Documents").place().expect("the column shows");
        let at = (f64::from(left + width / 2), f64::from(top + height - 20));
        app.press_at(at);
        app.release_at(at);
        app.settle();
        assert_eq!(title(&mut app), "Documents");
        app.expect_none(Role::Group, "letters");
    }

    #[test]
    fn several_can_be_chosen_in_one_and_then_none_goes_on() {
        let home = home();
        let mut app = letters(&home);
        app.click(Role::ListItem, "old");
        app.click_with(Role::ListItem, "ben.txt", Modifiers::CTRL);
        app.settle();
        assert!(is_chosen(&mut app, "letters", "old"));
        assert!(is_chosen(&mut app, "letters", "ben.txt"));
        app.expect_none(Role::Group, "old");
    }

    #[test]
    fn a_folder_elsewhere_has_the_view_that_is_its_own() {
        let home = home();
        let mut app = letters(&home);
        app.click(Role::TreeItem, "Music");
        app.settle();
        assert_eq!(title(&mut app), "Music");
        app.expect_none(Role::Group, "Documents");
    }

    #[test]
    fn a_folder_that_goes_takes_its_column_along() {
        let home = home();
        let mut app = letters(&home);
        app.click(Role::ListItem, "old");
        app.settle();
        app.expect(Role::Group, "old");
        fs::remove_dir_all(home.path("documents/letters/old")).unwrap();
        wait_for(&mut app, "the row of a folder that is gone stays", |app| {
            !app.within(Role::Group, "letters").items().iter().any(|row| row == "old")
        });
        app.expect_none(Role::Group, "old");
    }
}

mod as_administrator {
    use file_kit::work::Docd;
    use file_work::ask::{Answer, Ask};
    use file_work::plan::Moment;
    use file_work::said::{Entry, Group};

    use super::*;

    /// A folder with the name `name`.
    fn folder(name: &str) -> Entry {
        let (mode, modified) = (0o040_700, Moment(0, 0));
        Entry { name: name.into(), mode, size: 0, modified, owner: (1, 1) }
    }

    /// Atlas at the letters, that an administrator let the person look into.
    fn looking(home: &Scratch) -> (TestApp, Played) {
        let docd = Played::new(home, |ask| match ask {
            Ask::Look { folder: at } if at.ends_with("/letters") => {
                vec![Answer::Folder(Group { rows: vec![folder("secret")], more: false })]
            }
            Ask::Look { .. } => {
                vec![Answer::Folder(Group { rows: vec![folder("deeper")], more: false })]
            }
            _ => Vec::new(),
        });
        let common = home.common().served_by(Docd::new(docd.socket.clone()));
        let mut app = atlas_of(common, Where::Administrator(home.path("documents/letters")));
        app.settle();
        app.expect(Role::Row, "secret");
        (app, docd)
    }

    fn says(app: &mut TestApp, words: &str) {
        app.find_containing(Role::Status, words);
    }

    #[test]
    fn it_ends_after_five_minutes_and_says_how_many_are_left() {
        let home = home();
        let (mut app, _docd) = looking(&home);
        assert_eq!(title(&mut app), "letters, as administrator");
        says(&mut app, "It ends in 5 minutes.");
        app.advance(Duration::from_secs(4 * 60 + 1));
        says(&mut app, "It ends in 1 minute.");
        // The folders beneath are a part of the same look.
        app.double_click(Role::Row, "secret");
        app.settle();
        app.expect(Role::Row, "deeper");
        says(&mut app, "It ends in 1 minute.");
        app.press("alt+left");
        app.settle();
        assert_eq!(title(&mut app), "letters, as administrator");
        app.advance(Duration::from_secs(60));
        app.settle();
        assert_eq!(title(&mut app), "letters");
        app.expect_none(Role::Row, "secret");
        app.expect(Role::Row, "anna.txt");
    }

    #[test]
    fn it_ends_at_once_when_the_person_says_so_or_goes_elsewhere() {
        let home = home();
        let (mut app, docd) = looking(&home);
        let folder = home.path("documents/letters");
        while docd.asked() != (Ask::Look { folder: folder.clone() }) {}
        app.click(Role::Button, "End now");
        app.settle();
        assert_eq!(title(&mut app), "letters");
        app.expect_none(Role::Row, "secret");
        while docd.asked() != (Ask::EndLook { folder: folder.clone() }) {}

        let (mut app, _docd) = {
            drop((app, docd));
            fs::remove_file(home.path("docd")).unwrap();
            looking(&home)
        };
        app.press("alt+home");
        app.settle();
        // Nobody is asked for a password again by going back.
        app.press("alt+left");
        app.settle();
        assert_eq!(title(&mut app), "letters");
    }
}

mod gone {
    use file_kit::work::Docd;
    use file_work::ask::{Answer, Ask, Trashed, Work};
    use file_work::plan::{Act, Item};
    use file_work::said::Group;

    use super::*;

    #[test]
    fn a_folder_that_is_in_the_trash_is_put_back_from_where_it_was() {
        let home = home();
        let (work, letters) = (home.path("documents/work"), home.path("documents/letters"));
        let from = letters.clone();
        let thrown = move |at: &str, from: &str, when: &str| Trashed {
            at: at.into(),
            from: Some(from.into()),
            when: Some(when.into()),
            until: None,
            folder: true,
            size: 0,
            drive: "/".into(),
        };
        let docd = Played::new(&home, move |ask| match ask {
            Ask::Trash => vec![Answer::Trashed(Group {
                rows: vec![
                    thrown("/trash/letters", &from, "2020-02-01T10:00:00"),
                    thrown("/trash/letters.2", &from, "2020-02-02T10:00:00"),
                    thrown("/trash/work", &work, "2020-02-03T10:00:00"),
                ],
                more: false,
            })],
            _ => Vec::new(),
        });
        let common = home.common().served_by(Docd::new(docd.socket.clone()));
        let mut app = atlas_of(common, Where::Folder(format!("{letters}/old")));
        app.settle();
        app.expect(Role::Row, "1999.txt");
        // The sidebar says how much is in the Trash.
        while docd.asked_yet().is_some() {}
        fs::remove_dir_all(&letters).unwrap();
        // The folder tells of it in its own time.
        let begun = Instant::now();
        while docd.asked_yet() != Some(Ask::Trash) {
            assert!(begun.elapsed() < PATIENCE, "a folder that is gone is not looked for");
            thread::sleep(Duration::from_millis(10));
            app.settle();
        }
        app.settle();
        app.find_containing(Role::Label, "It has been in the Trash since February 2, 2020.");
        app.expect(Role::Button, "Go to letters");
        app.click(Role::Button, "Put it back");
        let Ask::Do(Work { act, items, .. }) = docd.asked() else { panic!("no work was asked") };
        assert_eq!((act, items.items), (Act::PutBack, vec![Item::new("/trash/letters.2")]));
    }

    #[test]
    fn a_drive_that_was_taken_out_is_waited_for() {
        let home = home();
        let mut app = atlas_of(home.common(), Where::Folder("/volumes/NOT THERE/Camera".into()));
        app.settle();
        app.expect(Role::Label, "Put it back in and this goes on by itself.");
        app.find_containing(Role::Heading, "NOT THERE");
    }
}

mod by_the_keys {
    use file_kit::work::Docd;
    use file_work::ask::{Answer, Ask, End, Work};
    use file_work::plan::{Act, Item};
    use file_work::said::{Checked, Ended, How};

    use super::*;

    /// Makes the folder that is asked for, as docd does.
    fn makes(ask: &Ask) -> Vec<Answer> {
        let Ask::Do(Work { act: Act::MakeFolder, items, .. }) = ask else { return Vec::new() };
        let made = items.items[0].to.clone().unwrap();
        fs::create_dir(&made).unwrap();
        let ended = Ended {
            how: How::Done,
            done: 1,
            of: 1,
            bytes: 0,
            stayed: 0,
            left: 0,
            not_kept: Vec::new(),
            checked: Checked::No,
        };
        vec![Answer::Ended(Box::new(End {
            act: Some(1),
            ended,
            left: Vec::new(),
            made: vec![made],
        }))]
    }

    #[test]
    fn a_folder_is_gone_to_and_one_is_made_there_and_named() {
        let home = home();
        let docd = Played::new(&home, makes);
        let common = home.common().served_by(Docd::new(docd.socket.clone()));
        let mut app = atlas_of(common, Where::Folder(home.path("music")));
        app.press("ctrl+l");
        app.type_text("~/documents/work");
        app.press("Enter");
        app.settle();
        assert_eq!(title(&mut app), "work");
        app.press("ctrl+shift+n");
        let made = home.path("documents/work/New folder");
        let begun = Instant::now();
        while !fs::exists(&made).unwrap() {
            assert!(begun.elapsed() < PATIENCE, "no folder is made");
            thread::sleep(Duration::from_millis(10));
            app.settle();
        }
        while app.focused().is_none_or(|found| found.value() != "New folder") {
            assert!(begun.elapsed() < PATIENCE, "it is given no name");
            thread::sleep(Duration::from_millis(10));
            app.settle();
        }
        app.type_text("New one");
        app.press("Enter");
        let named = home.path("documents/work/New one");
        loop {
            if let Ask::Do(Work { act: Act::Rename, items, .. }) = docd.asked() {
                let [Item { path, to, .. }] = &items.items[..] else { panic!("{items:?}") };
                assert_eq!((path, to.as_ref()), (&made, Some(&named)));
                return;
            }
        }
    }
}
