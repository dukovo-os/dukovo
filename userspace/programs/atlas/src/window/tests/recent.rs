// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The files that were opened lately, in the window and in the sidebar.

use std::sync::{Arc, Mutex};

use file_kit::work::Docd;
use file_work::apps::{Answer as Says, Manage, Opens, Recent};
use file_work::ask::{Answer, Ask};
use file_work::plan::Moment;
use file_work::said::Group;
use settings_file::desktop;

use super::*;

/// December 26, 2019, at noon in Greenwich.
const LONG_AGO: i64 = 1_577_361_600;

/// The files that docd says were opened lately, and what it was asked to
/// take off the list.
#[derive(Default)]
struct Lately {
    files: Vec<Recent>,
    forgotten: Vec<Vec<String>>,
}

/// A window at the list, which holds a plan and a budget of one folder and a
/// song of another, each opened a day before the one before.
fn recent(home: &Scratch) -> (TestApp, Arc<Mutex<Lately>>, Played) {
    home.write("music/song.flac", "la la la");
    let names = ["documents/plan.txt", "music/song.flac", "documents/work/budget.txt"];
    let (mut app, lately, docd) = recent_with(home, &names);
    wait_for(&mut app, "no list", |app| app.has(Role::Row, "plan.txt"));
    (app, lately, docd)
}

/// A window at the list that holds what is called `names` in `home`.
fn recent_with(home: &Scratch, names: &[&str]) -> (TestApp, Arc<Mutex<Lately>>, Played) {
    let files = names.iter().zip((0..).step_by(24 * 3600)).map(|(name, before)| Recent {
        path: home.path(name),
        at: Moment(LONG_AGO - before, 0),
        times: 1,
        app: None,
    });
    let lately = Lately { files: files.collect(), ..Lately::default() };
    let lately = Arc::new(Mutex::new(lately));
    let kept = Arc::clone(&lately);
    let docd = Played::new(home, move |ask| {
        let mut kept = kept.lock().unwrap();
        let says = match ask {
            Ask::Manage(Manage::Recents) => Says::Recents,
            Ask::Manage(Manage::Recent { .. }) => {
                Says::Recent(Group { rows: kept.files.clone(), more: false })
            }
            Ask::Manage(Manage::Forget { files }) => {
                kept.files.retain(|file| !files.is_empty() && !files.contains(&file.path));
                kept.forgotten.push(files.clone());
                Says::Ok
            }
            // No app starts from a test.
            Ask::Manage(Manage::Open(_)) => {
                Says::Opens(Opens { starts: Vec::new(), left: Vec::new() })
            }
            _ => return Vec::new(),
        };
        vec![Answer::App(says)]
    });
    let common = home.common().served_by(Docd::new(docd.socket.clone()));
    (atlas_of(common, Where::Recent), lately, docd)
}

#[test]
fn each_file_says_where_it_is_and_the_last_one_opened_comes_first() {
    let home = home();
    let (mut app, ..) = recent(&home);
    assert_eq!(title(&mut app), "Recent");
    app.expect(Role::Label, "Files you opened or saved in the last 30 days");
    app.expect(Role::ColumnHeader, "In");
    app.expect(Role::ColumnHeader, "Opened");
    let mut at = |name| app.find(Role::Row, name).position().map(|(at, _)| at);
    let places = ["plan.txt", "song.flac", "budget.txt"].map(&mut at);
    assert_eq!(places, [Some(1), Some(2), Some(3)]);
    // The heading has the month and the year.
    app.expect(Role::Cell, "December 26");
    app.check_accessibility();
    app.click(Role::Row, "song.flac");
    app.click(Role::Button, "Show in its folder");
    app.settle();
    assert_eq!(title(&mut app), "Music");
    assert!(app.find(Role::Row, "song.flac").is_selected());
}

#[test]
fn a_file_leaves_the_list_and_stays_where_it_is() {
    let home = home();
    let (mut app, lately, _docd) = recent(&home);
    app.click(Role::Row, "song.flac");
    app.click(Role::Button, "Take out of this list");
    let forgotten = || lately.lock().unwrap().forgotten.clone();
    wait_for(&mut app, "nothing was taken out", |_| !forgotten().is_empty());
    assert_eq!(forgotten(), [[home.path("music/song.flac")]]);
    app.press("F5");
    wait_for(&mut app, "it is there yet", |app| !app.has(Role::Row, "song.flac"));
    assert!(std::path::Path::new(&home.path("music/song.flac")).exists());

    // The whole list is asked for with no name.
    app.right_click_at((800.0, 480.0));
    app.click(Role::MenuItem, "Clear this list");
    wait_for(&mut app, "nothing was cleared", |_| forgotten().len() == 2);
    assert_eq!(forgotten()[1], [""; 0]);
    app.press("F5");
    wait_for(&mut app, "it is full yet", |app| {
        app.has(Role::Heading, "Files you open show up here")
    });
}

#[test]
fn the_field_leaves_what_fits_of_the_recent_files() {
    let home = home();
    let (mut app, ..) = recent(&home);
    app.press("Ctrl+F");
    app.type_text("budg");
    app.settle();
    app.expect(Role::Row, "budget.txt");
    app.expect_none(Role::Row, "plan.txt");
}

#[test]
fn the_page_says_that_no_list_is_kept() {
    let home = home();
    home.write(desktop::PERSONAL, r#"{"super_menu": {"show_recent": false}}"#);
    let (mut app, ..) = recent_with(&home, &[]);
    let says = "Files you open are not listed";
    wait_for(&mut app, "it says nothing", |app| app.has(Role::Heading, says));
    app.expect(Role::Button, "Open the settings");
}

/// A window at the home folder, whose files `docd` knows.
fn at_home(home: &Scratch, docd: &Played) -> TestApp {
    let common = home.common().served_by(Docd::new(docd.socket.clone()));
    let mut app = atlas_of(common, Where::Folder(home.path("")));
    wait_for(&mut app, "no row", |app| app.has(Role::GridCell, "plan.txt"));
    app
}

#[test]
fn the_home_folder_has_the_last_of_them_over_it() {
    let home = home();
    let (app, lately, docd) = recent(&home);
    drop(app);
    let mut app = at_home(&home, &docd);
    app.check_accessibility();
    app.find(Role::Group, "Recent files").snapshot("recent-row");
    while docd.asked_yet().is_some() {}
    app.double_click(Role::GridCell, "budget.txt");
    wait_for(&mut app, "nothing was opened", |_| match docd.asked_yet() {
        Some(Ask::Manage(Manage::Open(open))) => {
            assert_eq!(open.files, [home.path("documents/work/budget.txt")]);
            true
        }
        _ => false,
    });
    app.right_click(Role::GridCell, "song.flac");
    app.click(Role::MenuItem, "Take out of this list");
    let forgotten = || lately.lock().unwrap().forgotten.clone();
    wait_for(&mut app, "nothing was taken out", |_| !forgotten().is_empty());
    assert_eq!(forgotten(), [[home.path("music/song.flac")]]);
    app.right_click(Role::GridCell, "song.flac");
    app.click(Role::MenuItem, "Show in its folder");
    app.settle();
    assert_eq!(title(&mut app), "Music");
    app.expect_none(Role::GridCell, "plan.txt");
}

#[test]
fn the_row_has_what_fits_and_goes_when_somebody_hides_it() {
    let home = home();
    let (app, _, docd) = recent(&home);
    drop(app);
    let mut app = at_home(&home, &docd);
    app.resize(360, 700);
    app.settle();
    app.expect(Role::GridCell, "budget.txt");
    app.resize(300, 700);
    app.settle();
    app.expect(Role::GridCell, "song.flac");
    app.expect_none(Role::GridCell, "budget.txt");
    // A low window has its room for the folder.
    app.resize(1280, 400);
    app.settle();
    app.expect_none(Role::GridCell, "plan.txt");
    app.resize(1280, 760);
    app.settle();
    app.click(Role::Button, "Hide this row");
    app.settle();
    app.expect_none(Role::GridCell, "plan.txt");
    app.click(Role::PopupButton, "Organize");
    app.click(Role::MenuItem, "Panes");
    app.click(Role::CheckMenuItem, "Recent files over your home folder");
    app.settle();
    app.expect(Role::GridCell, "plan.txt");
}

#[test]
fn where_each_file_is_has_the_room_that_is_free() {
    let home = home();
    let (mut app, ..) = recent(&home);
    app.resize(1400, 700);
    app.settle();
    let mut width = |column| app.find(Role::ColumnHeader, column).place().unwrap()[2];
    let (folder, opened) = (width("In"), width("Opened"));
    assert!(folder > 2 * opened, "{folder} and {opened}");
}
