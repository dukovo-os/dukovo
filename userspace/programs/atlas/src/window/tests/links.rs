// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The links by which the desktop has Atlas do things: each opens the window
//! that it is for, and one that names nothing opens none.

use dukui::clipboard::ClipboardData;
use file_kit::search::Finder;
use file_kit::work::Docd;
use file_work::ask::Ask;
use file_work::plan::Act;
use file_work::testing::done;

use super::*;
use crate::app::app as whole;
use crate::insides::{Insides, shows};

/// The program with the windows of `links` open, beside one at home.
fn opened(home: &Scratch, links: &[&str]) -> TestApp {
    opened_with(home.common(), links)
}

fn opened_with(common: Common, links: &[&str]) -> TestApp {
    let mut app = TestApp::new(whole(move || common));
    app.settle();
    for link in links {
        app.open_link(link, Origin::Person);
        app.settle();
    }
    app
}

/// The titles of all windows but the first.
fn titles(app: &mut TestApp) -> Vec<String> {
    let count = app.windows();
    let title = |at| app.window(at).title().replace(['\u{2068}', '\u{2069}'], "");
    (1..count).map(title).collect()
}

#[test]
fn a_link_opens_the_window_that_it_is_for() {
    let home = home();
    let link = |does: &str, path: &str| format!("atlas://do/{does}?{}", home.path(path));
    let properties = link("properties", "documents/plan.txt");
    let rename = link("rename", "documents/letters/anna.txt");
    let versions = link("previous-versions", "documents/letters/anna.txt");
    let mut app = opened(&home, &["atlas://computer", &properties, &rename, &versions]);
    let titles = titles(&mut app);
    assert_eq!(titles[..3], ["Computer", "Properties of plan.txt", "letters"]);
    assert_eq!(titles[3..], ["Properties of anna.txt"]);
    // What is to be done is begun, with the file chosen.
    app.window(3);
    assert!(app.find(Role::Row, "anna.txt").is_selected());
    app.expect(Role::TextField, "Rename");
}

#[test]
fn a_link_to_a_preview_shows_what_is_in_the_file_at_its_path() {
    let home = home();
    let (insides, docd) = Insides::in_home(&home);
    let path = home.path("documents/plan.txt");
    insides.put_text(path.clone(), "Walk Duke at 7.");
    let link = format!("atlas://do/preview?{path}");
    let mut app = opened_with(home.common().served_by(docd), &[&link]);
    assert_eq!(titles(&mut app), ["plan.txt"]);
    shows(&mut app, 1, "plan.txt", "Walk Duke at 7.");
    // These are the keys that the boot test atlas-inside presses.
    for key in ["tab", "ctrl+a", "ctrl+c"] {
        app.press(key);
        app.settle();
    }
    assert_eq!(app.clipboard(), Some(ClipboardData::text("Walk Duke at 7.")));
}

#[test]
fn files_that_come_with_the_system_s_launcher_have_one_preview_and_no_other_window() {
    let home = home();
    let common = home.common();
    let mut app = TestApp::new(whole(move || common));
    let paths = ["documents/plan.txt", "documents/letters/ben.txt"].map(|path| home.path(path));
    app.launch_with(["atlas://preview", &paths[0], &paths[1]]);
    app.settle();
    assert_eq!((app.windows(), app.window(0).title()), (1, "plan.txt".into()));
    app.press("Right");
    app.settle();
    assert_eq!(app.window(0).title(), "ben.txt");
    app.press("Right");
    app.settle();
    assert_eq!(app.window(0).title(), "ben.txt", "two were asked for");
}

#[test]
fn from_a_file_that_comes_alone_the_arrows_go_to_those_like_it_in_its_folder() {
    let home = home();
    home.write("documents/letters/lake.jpg", "x");
    let common = home.common();
    let mut app = TestApp::new(whole(move || common));
    app.launch_with(["atlas://preview", &home.path("documents/letters/anna.txt")]);
    wait_for(&mut app, "the files beside it", |app| app.has(Role::Label, "1 of 2"));
    app.press("Right");
    app.settle();
    assert_eq!(app.window(0).title(), "ben.txt");
    app.launch_with(["atlas://preview", &home.path("documents/gone.txt")]);
    app.settle();
    assert_eq!(app.windows(), 2, "a window of files opens where nothing is there to show");
}

#[test]
fn a_file_or_a_folder_shows_in_the_folder_that_it_is_in_and_once_there() {
    let home = home();
    let link = |path: &str| format!("atlas://do/open-its-folder?{}", home.path(path));
    // A tab of the window that is open, as the settings have it.
    let mut app = opened(&home, &[&link("documents/letters")]);
    assert_eq!(app.windows(), 1);
    app.expect(Role::Tab, "Documents");
    assert!(app.find(Role::Row, "letters").is_selected());
    // The folder is open now, and shows the other file where it is.
    app.open_link(&link("documents/plan.txt"), Origin::Person);
    app.settle();
    assert_eq!(app.windows(), 1);
    assert!(app.find(Role::Tab, "Documents").is_selected());
    assert!(app.find(Role::Row, "plan.txt").is_selected());
    assert!(!app.find(Role::Row, "letters").is_selected());
}

#[test]
fn a_search_that_was_typed_elsewhere_goes_on_here() {
    let home = home();
    // None answers there, so the files of the computer are not searched.
    let common = home.common().finding_with(Finder::at(home.path(".find"), home.path("")));
    let mut app = opened_with(common, &[&file_kit::asked::search("größe & \"plan\"")]);
    assert_eq!(titles(&mut app), ["größe & \"plan\", everywhere"]);
}

#[test]
fn a_link_that_names_nothing_of_atlas_opens_a_window_at_home_at_most() {
    let home = home();
    let links = ["atlas://names/x-2", "atlas://names/7", "atlas://do/reboot?/a", "atlas://attic"];
    let mut app = opened(&home, &links);
    assert!(titles(&mut app).iter().all(|title| title == "Home"), "{:?}", titles(&mut app));
}

#[test]
fn a_file_is_put_on_the_desktop_as_a_link() {
    let home = home();
    let docd = Played::new(&home, |_| vec![done(Some(1), Vec::new())]);
    let common = home.common().served_by(Docd::new(docd.socket.clone()));
    let mut app = atlas_of(common, Where::Folder(home.path("documents/letters")));
    app.right_click(Role::Row, "anna.txt");
    app.click(Role::MenuItem, "More");
    app.click(Role::MenuItem, "Put on the desktop");
    app.settle();
    let work = loop {
        if let Ask::Do(work) = docd.asked() {
            break work;
        }
    };
    let [item] = &work.items.items[..] else { panic!("{work:?}") };
    let from = home.path("documents/letters/anna.txt");
    let to = home.path("desktop/anna.txt");
    assert_eq!((work.act.clone(), &item.path, item.to.as_ref()), (Act::Link, &from, Some(&to)));
    assert!(item.free, "a name that is taken gets another");
}
