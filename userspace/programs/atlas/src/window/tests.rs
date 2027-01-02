// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window, driven without a window server over files in a folder of its
//! own, which is the home of the person who looks. No docd answers but where
//! a test plays one, so that nothing here changes a file.

use std::time::{Duration, Instant};
use std::{fs, iter, thread};

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::{Modifiers, TestApp};
use file_kit::opening::PREVIEW;
use file_kit::places::Where;
use file_work::apps::{self, Open, Opens, Start, With};
use file_work::ask::Answer;

use super::Atlas;
use crate::common::Common;
use crate::kept::Kept;
use crate::pane::Left;
use crate::pictured::Pictured;
use crate::scratch::Scratch;
use file_work::testing::{PATIENCE, Played};

mod archives;
mod branches;
mod chosen;
mod details;
mod earlier;
mod elsewhere;
mod folder_lines;
mod free_room;
mod links;
mod new_folders;
mod order;
mod pictures;
mod previewing;
mod recent;
mod renaming;
mod searching;
mod tabs;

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
pub(crate) fn atlas_of(common: Common, at: Where) -> TestApp {
    let app = App::new("org.dukovo.atlas.test")
        .model_with(move || common)
        .model_with(|| Pictured::new(Shared::of_app()))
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

/// What docd answers `open` where the system's preview opens all of it.
fn in_preview(open: &Open) -> Answer {
    let with = With::of(PREVIEW);
    let files = open.files.clone();
    let start = Start { with, name: "Preview".into(), terminal: false, files, asked: None };
    Answer::App(apps::Answer::Opens(Opens { starts: vec![start], left: Vec::new() }))
}

/// Runs `app` until `is_there`, which takes its own time.
pub(crate) fn wait_for(
    app: &mut TestApp,
    what: &str,
    mut is_there: impl FnMut(&mut TestApp) -> bool,
) {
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
fn the_drives_have_the_focus_and_the_name_of_their_place() {
    let home = home();
    let mut app = atlas_of(home.common(), Where::Computer);
    assert!(app.find(Role::Grid, "Computer").has_focus());
}

#[test]
fn the_menu_of_views_sets_the_size_of_the_icons_with_a_slider() {
    let home = home();
    let mut app = atlas(&home, "documents");
    app.click(Role::PopupButton, "Views");
    app.settle();
    let before: u16 = app.find(Role::Slider, "Icon size").value().parse().unwrap();
    app.find(Role::Slider, "Icon size").perform(dukui::access::Action::SetValue(200.0));
    app.settle();
    assert_ne!(before, 200);
    assert_eq!(app.find(Role::Slider, "Icon size").value(), "200");
    app.check_accessibility();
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
        // The folder tells of it in its own time.
        let begun = Instant::now();
        while app.within(Role::Group, "letters").items().iter().any(|row| row == "old") {
            assert!(begun.elapsed() < PATIENCE, "the row of a folder that is gone stays");
            thread::sleep(Duration::from_millis(10));
            app.settle();
        }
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

mod two_folders {
    use super::*;

    #[test]
    fn f6_goes_across_and_what_is_done_then_is_done_there() {
        let home = home();
        let mut app = atlas(&home, "documents/letters");
        app.press("Ctrl+\\");
        app.settle();
        assert_eq!(title(&mut app), "letters | letters");
        app.press("Alt+Up");
        app.settle();
        assert_eq!(title(&mut app), "letters | Documents");
        app.press("F6");
        app.press("Alt+Up");
        app.press("Alt+Up");
        app.settle();
        assert!(title(&mut app).ends_with("| Documents"), "the other side stays");
        assert!(!title(&mut app).starts_with("letters"));
    }

    #[test]
    fn the_arrow_behind_a_long_name_stays_whole() {
        let home = home();
        let name = "What we wrote to each other in the years before the war";
        home.folder(name);
        let mut app = atlas(&home, name);
        let arrow = format!("Folders in {name}");
        let whole = app.find(Role::PopupButton, &arrow).place().unwrap();
        app.press("Ctrl+\\");
        app.resize(700, 480);
        app.settle();
        let beside = app.find_nth(Role::PopupButton, &arrow, 0).place().unwrap();
        assert_eq!(beside[2], whole[2]);
    }

    #[test]
    fn a_narrow_list_lets_the_kind_go_first_and_the_name_never() {
        let home = home();
        let mut app = atlas(&home, "documents/letters");
        app.expect(Role::Row, "anna.txt");
        for (width, shown) in [
            // A small screen.
            (640, &["Changed", "Size"][..]),
            // The same with the largest text.
            (360, &[]),
            (1280, &["Changed", "Kind", "Size"]),
        ] {
            app.resize(width, 480);
            app.settle();
            app.expect(Role::ColumnHeader, "Name");
            for column in ["Changed", "Kind", "Size"] {
                if shown.contains(&column) {
                    app.expect(Role::ColumnHeader, column);
                } else {
                    app.expect_none(Role::ColumnHeader, column);
                }
            }
        }
    }
}

mod dropping {
    use file_kit::work::Docd;
    use file_work::ask::{Ask, Work};
    use file_work::plan::{Act, Item, Seen};

    use super::*;
    use file_work::testing::done;

    /// The keys of the views, and what their rows are to a reader.
    const VIEWS: [(&str, Role); 9] = [
        ("Ctrl+1", Role::GridCell),
        ("Ctrl+2", Role::GridCell),
        ("Ctrl+3", Role::GridCell),
        ("Ctrl+4", Role::GridCell),
        ("Ctrl+5", Role::GridCell),
        ("Ctrl+6", Role::Row),
        ("Ctrl+7", Role::GridCell),
        ("Ctrl+8", Role::ListItem),
        ("Ctrl+9", Role::ListItem),
    ];

    /// In every view of the folder `at`, once `keys` were pressed there,
    /// drops the file `name` on the folder `onto` and looks what docd is
    /// asked to do.
    fn drop_in_every_view(home: &Scratch, at: &str, keys: &str, name: &str, onto: &str) {
        let docd = Played::new(home, |ask| match ask {
            Ask::Do(_) => vec![done(None, Vec::new())],
            _ => Vec::new(),
        });
        let common = home.common().served_by(Docd::new(docd.socket.clone()));
        let mut app = atlas_of(common, Where::Folder(home.path(at)));
        // Room for two rows of the largest icons.
        app.resize(1400, 1200);
        for (view, role) in VIEWS {
            app.press(view);
            app.press(keys);
            // The bar with Undo from the last drop is over the last rows.
            app.advance(Duration::from_secs(10));
            app.settle();
            // A press beside the name of a row that is not chosen draws a
            // frame, and a second one at once opens the file.
            app.click(role, name);
            app.advance(Duration::from_secs(1));
            app.drag((role, name), (role, onto));
            let Work { act, items, .. } = loop {
                if let Ask::Do(work) = docd.asked() {
                    break work;
                }
            };
            let path = |name: &str| home.path(&format!("{at}/{name}"));
            assert_eq!(act, Act::Move, "{view}");
            // docd is told which file was taken up.
            let seen = fs::metadata(path(name)).map(|file| Seen::from(&file)).ok();
            let to = path(&format!("{onto}/{name}"));
            let expected = [Item { seen, ..Item::going(path(name), to) }];
            assert_eq!(items.items, expected, "{view}");
        }
    }

    #[test]
    fn a_file_goes_into_the_folder_it_is_dropped_on() {
        drop_in_every_view(&home(), "documents", "Home", "plan.txt", "work");
    }

    #[test]
    fn a_file_goes_into_the_folder_it_is_dropped_on_in_groups() {
        let home = home();
        home.write("downloads/new.txt", "New");
        home.folder("downloads/kept");
        drop_in_every_view(&home, "downloads", "Home", "new.txt", "kept");
    }

    #[test]
    fn a_file_goes_into_the_folder_it_is_dropped_on_in_a_list_that_was_scrolled() {
        let home = home();
        for n in 0..300 {
            home.folder(&format!("documents/many/n{n:03}"));
        }
        home.write("documents/many/z.txt", "Last");
        drop_in_every_view(&home, "documents/many", "End", "z.txt", "n299");
    }
}

mod by_the_keys {
    use dukui::clipboard::ClipboardData;
    use file_kit::work::Docd;
    use file_work::ask::{Answer, Ask, Refusal, Work};
    use file_work::plan::{Act, Item};

    use super::*;
    use file_work::testing::done;

    /// Makes the folder that is asked for, as docd does.
    fn makes(ask: &Ask) -> Vec<Answer> {
        let Ask::Do(Work { act: Act::MakeFolder, items, .. }) = ask else { return Vec::new() };
        let made = items.items[0].to.clone().unwrap();
        fs::create_dir(&made).unwrap();
        vec![done(Some(1), vec![made])]
    }

    /// An app whose address, opened by keys, holds `documents/wrok` and says
    /// that it leads nowhere.
    fn wrongly_typed(home: &Scratch) -> TestApp {
        let mut app = atlas_of(home.common(), Where::Folder(home.path("music")));
        app.press("ctrl+l");
        app.type_text("~/documents/wrok");
        app.press("Enter");
        app.settle();
        let said = app.announcements().pop().unwrap().text;
        let near = "There is no “wrok” in Documents. Did you mean “work”? The Tab key leads to it.";
        assert_eq!(said, near);
        app
    }

    #[test]
    fn a_path_is_typed_anew_over_one_that_leads_nowhere() {
        let home = home();
        let mut app = wrongly_typed(&home);
        app.press("ctrl+l");
        app.type_text("~/documents/work");
        app.press("Enter");
        app.settle();
        assert_eq!(title(&mut app), "work");
    }

    #[test]
    fn a_path_that_leads_nowhere_stays_to_be_mended() {
        let home = home();
        let mut app = wrongly_typed(&home);
        assert_eq!(app.focused().unwrap().value(), "~/documents/wrok");
        for _ in 0..3 {
            app.press("Backspace");
        }
        app.type_text("ork");
        app.press("Enter");
        app.settle();
        assert_eq!(title(&mut app), "work");
    }

    #[test]
    fn a_name_that_is_near_the_one_typed_is_a_link_to_its_folder() {
        let home = home();
        let mut app = wrongly_typed(&home);
        app.press("Tab");
        app.press("Enter");
        app.settle();
        assert_eq!(title(&mut app), "work");
        app.expect_none(Role::Button, "Did you mean work?");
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

    #[test]
    fn files_are_deleted_for_good_by_keys_and_never_by_enter_alone() {
        let home = home();
        let docd = Played::new(&home, |_| vec![done(Some(1), Vec::new())]);
        let common = home.common().served_by(Docd::new(docd.socket.clone()));
        let mut app = atlas_of(common, Where::Folder(home.path("documents/letters")));
        app.press("ctrl+a");
        app.press("shift+Delete");
        assert_eq!(app.focused().unwrap().text(), "Keep them");
        app.press("Enter");
        app.expect_none(Role::Button, "Keep them");
        let is_delete = |ask: Ask| matches!(ask, Ask::Do(Work { act: Act::Delete, .. }));
        assert!(!iter::from_fn(|| docd.asked_yet()).any(is_delete));
        app.press("shift+Delete");
        app.press("Tab");
        app.press("Enter");
        while !is_delete(docd.asked()) {}
    }

    #[test]
    fn the_keyboard_is_in_the_files_wherever_the_address_led() {
        let home = home();
        home.folder("documents/work/nothing");
        let mut app = atlas_of(home.common(), Where::Folder(home.path("documents/letters")));
        let mut goes = |to: &str| {
            app.press("ctrl+l");
            app.type_text(to);
            app.press("Enter");
            app.settle();
            app.focused().unwrap().text()
        };
        // Where it is already, to a folder with nothing in it, and back.
        assert_eq!(goes("~/documents/letters"), "letters");
        assert_eq!(goes("~/documents/work/nothing"), "nothing");
        assert_eq!(goes("~/documents/letters"), "letters");
        wait_for(&mut app, "the letters are not read", |app| app.has(Role::Row, "ben.txt"));
        app.type_text("ben");
        app.settle();
        assert!(app.find(Role::Row, "ben.txt").is_selected());
        app.press("ctrl+l");
        app.press("Enter");
        app.settle();
        assert!(app.find(Role::Row, "ben.txt").is_selected(), "what was chosen stays");
        assert_eq!(app.focused().unwrap().text(), "ben.txt");
    }

    #[test]
    fn a_drop_with_the_other_button_asks_what_becomes_of_the_files() {
        let home = home();
        let docd = Played::new(&home, |ask| match ask {
            Ask::Do(_) => vec![done(None, Vec::new())],
            _ => Vec::new(),
        });
        let common = home.common().served_by(Docd::new(docd.socket.clone()));
        let mut app = atlas_of(common, Where::Folder(home.path("documents")));
        app.press("Ctrl+6");
        let rows = [(Role::Row, "plan.txt"), (Role::Row, "work")];
        for (line, act) in [("Copy here", Act::Copy), ("Link here", Act::Link)] {
            app.drag_with_secondary(rows[0], rows[1]);
            app.click(Role::MenuItem, line);
            let Work { act: asked, .. } = loop {
                if let Ask::Do(work) = docd.asked() {
                    break work;
                }
            };
            assert_eq!(asked, act);
            app.settle();
        }
        app.drag_with_secondary(rows[0], rows[1]);
        app.click(Role::MenuItem, "Never mind");
        app.settle();
        app.expect_none(Role::MenuItem, "Copy here");
        while let Some(ask) = docd.asked_yet() {
            assert!(!matches!(ask, Ask::Do(_)), "{ask:?}");
        }
        // The other button alone opens the menu of the file, and its folder
        // cannot take what is in it already.
        app.right_click(rows[0].0, rows[0].1);
        app.expect(Role::MenuItem, "Rename");
    }

    #[test]
    fn what_another_program_cut_is_moved_and_leaves_the_clipboard() {
        let home = home();
        home.write("music/song.flac", "la");
        let docd = Played::new(&home, |ask| match ask {
            Ask::Do(_) => vec![done(Some(4), Vec::new())],
            _ => Vec::new(),
        });
        let common = home.common().served_by(Docd::new(docd.socket.clone()));
        let mut app = atlas_of(common, Where::Folder(home.path("documents")));
        let pasted = |app: &mut TestApp| {
            app.press("Ctrl+V");
            app.settle();
            let mut asked = iter::from_fn(|| docd.asked_yet());
            asked.find_map(|ask| if let Ask::Do(work) = ask { Some(work.act) } else { None })
        };
        assert_eq!(pasted(&mut app), None);
        app.set_clipboard(&ClipboardData::files([FileRef::at(home.path("music/song.flac"))]).cut());
        assert_eq!(pasted(&mut app), Some(Act::Move));
        assert_eq!(pasted(&mut app), None, "a file is moved once");
    }

    #[test]
    fn what_was_cut_stays_on_the_clipboard_until_docd_takes_it() {
        let home = home();
        home.write("music/song.flac", "la");
        let mut refused = 0;
        let docd = Played::new(&home, move |ask| match ask {
            Ask::Do(_) if refused < 2 => {
                refused += 1;
                vec![Answer::Refused(Refusal::TooMany)]
            }
            Ask::Do(_) => vec![done(Some(4), Vec::new())],
            _ => Vec::new(),
        });
        let common = home.common().served_by(Docd::new(docd.socket.clone()));
        let mut app = atlas_of(common, Where::Folder(home.path("documents")));
        app.set_clipboard(&ClipboardData::files([FileRef::at(home.path("music/song.flac"))]).cut());
        for _ in 0..3 {
            let begun = Instant::now();
            // A press does nothing until the last one has its answer.
            let act = loop {
                app.press("Ctrl+V");
                app.settle();
                match docd.asked_yet() {
                    Some(Ask::Do(work)) => break work.act,
                    Some(_) => {}
                    None => thread::sleep(Duration::from_millis(10)),
                }
                assert!(begun.elapsed() < PATIENCE, "it is not asked again");
            };
            assert_eq!(act, Act::Move);
        }
        app.press("Ctrl+V");
        app.settle();
        let mut asked = iter::from_fn(|| docd.asked_yet());
        assert!(!asked.any(|ask| matches!(ask, Ask::Do(_))), "a file is moved once");
    }

    #[test]
    fn text_and_pictures_that_are_pasted_make_files_which_wait_for_a_name() {
        let home = home();
        // The file it is made of is gone by the time that docd is done, so
        // it is looked at here.
        let docd = Played::new(&home, |ask| match ask {
            Ask::Do(work) => {
                let item = &work.items.items[0];
                let to = item.to.clone().unwrap();
                std::fs::copy(&item.path, &to).unwrap();
                vec![done(Some(3), vec![to])]
            }
            _ => Vec::new(),
        });
        let common = home.common().served_by(Docd::new(docd.socket.clone()));
        let mut app = atlas_of(common, Where::Folder(home.path("documents")));
        let mut pasted = |data: &ClipboardData, name: &str| {
            app.set_clipboard(data);
            app.press("Ctrl+V");
            app.settle();
            let Work { act, items, .. } = loop {
                if let Ask::Do(work) = docd.asked() {
                    break work;
                }
            };
            let item = &items.items[0];
            let to = home.path(&format!("documents/{name}"));
            assert_eq!((act, item.to.as_deref(), item.free), (Act::MakeFile, Some(&*to), true));
            app.settle();
            assert!(!std::fs::exists(&item.path).unwrap(), "what it was made of is gone");
            let field = app.focused().map(|field| field.value());
            app.press("Enter");
            app.settle();
            (std::fs::read(to).unwrap(), field)
        };
        let (text, field) = pasted(&ClipboardData::text("Buy milk"), "Pasted text.txt");
        assert_eq!((&text[..], field), (&b"Buy milk"[..], Some("Pasted text.txt".into())));
        let (picture, _) = pasted(&ClipboardData::image(vec![1, 2, 3]), "Pasted picture.png");
        assert_eq!(picture, [1, 2, 3]);
    }
}
