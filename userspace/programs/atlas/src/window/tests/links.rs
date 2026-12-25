// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The links by which the desktop has Atlas do things: each opens the window
//! that it is for, and one that names nothing opens none.

use super::*;
use crate::app::app as whole;

/// The program with the windows of `links` open, beside one at home.
fn opened(home: &Scratch, links: &[&str]) -> TestApp {
    let common = home.common();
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
    let mut app = opened(&home, &[&file_kit::asked::search("größe & \"plan\"")]);
    assert_eq!(titles(&mut app), ["größe & \"plan\", everywhere"]);
}

#[test]
fn a_link_that_names_nothing_of_atlas_opens_a_window_at_home_at_most() {
    let home = home();
    let links = ["atlas://names/x-2", "atlas://names/7", "atlas://do/reboot?/a", "atlas://attic"];
    let mut app = opened(&home, &links);
    assert!(titles(&mut app).iter().all(|title| title == "Home"), "{:?}", titles(&mut app));
}
