// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The branch beside the name of a folder that Git keeps the history of.

use file_kit::settings::Change;
use settings_file::files::{Look, When};

use super::*;
use crate::common::CommonCommand;

/// Atlas at a folder with three that Git keeps and one that it does not, in
/// the view `look`.
fn projects(look: Look) -> (Scratch, TestApp) {
    let home = home();
    let long = format!("ref: refs/heads/{}/the-end\n", "x".repeat(242));
    for (folder, head) in [
        ("site", "ref: refs/heads/main\n"),
        ("trip", "1a2b3c4d5e6f708192a3b4c5d6e7f8091a2b3c4d\n"),
        ("a name that leaves no room for more", &long),
    ] {
        home.write(&format!("projects/{folder}/.git/HEAD"), head);
    }
    home.folder("projects/letters");
    let mut app = atlas(&home, "projects");
    app.run(CommonCommand::Change(Change::DefaultLook(look)));
    (home, app)
}

/// Waits until `is_there` is true of the window.
fn until(app: &mut TestApp, what: &str, is_there: impl Fn(&mut TestApp) -> bool) {
    let begun = Instant::now();
    while !is_there(app) {
        if begun.elapsed() > PATIENCE {
            // It says all that there is in its place.
            app.expect(Role::Label, what);
        }
        thread::sleep(Duration::from_millis(10));
        app.settle();
    }
}

/// Waits until the reader says `name` of the name of a row in Details.
fn says(app: &mut TestApp, name: &str) {
    until(app, name, |app| app.has(Role::RowHeader, name));
}

#[test]
fn a_folder_at_a_branch_has_it_beside_its_name_and_others_have_none() {
    let (_home, mut app) = projects(Look::List);
    until(&mut app, "the branch", |app| app.has(Role::GridCell, "site, on branch main"));
    app.expect(Role::GridCell, "trip, at commit 1a2b3c4");
    app.expect(Role::GridCell, "letters");
    app.find(Role::Grid, "projects").snapshot("branches");
}

#[test]
fn the_reader_and_the_details_of_a_folder_say_its_branch() {
    let (_home, mut app) = projects(Look::Details);
    says(&mut app, "site, on branch main");
    says(&mut app, "trip, at commit 1a2b3c4");
    app.expect(Role::RowHeader, "letters");
    app.expect_none(Role::Label, "Git branch:");
    app.click(Role::Row, "site");
    app.expect(Role::Label, "Git branch:");
    app.expect(Role::Label, "main");
    app.click(Role::Row, "letters");
    app.expect_none(Role::Label, "Git branch:");
    app.double_click(Role::Row, "trip");
    until(&mut app, "its own details", |app| app.has(Role::Label, "at 1a2b3c4"));
}

#[test]
fn another_branch_shows_while_the_window_is_open() {
    let (home, mut app) = projects(Look::Details);
    says(&mut app, "site, on branch main");
    // As Git does it: a whole new file in place of the old one.
    home.write("projects/site/.git/HEAD.lock", "ref: refs/heads/next\n");
    let head = home.path("projects/site/.git/HEAD");
    std::fs::rename(format!("{head}.lock"), head).unwrap();
    says(&mut app, "site, on branch next");
}

#[test]
fn a_person_who_turns_branches_off_sees_none() {
    let (_home, mut app) = projects(Look::Details);
    says(&mut app, "site, on branch main");
    app.run(CommonCommand::Change(Change::Branches(When::Never)));
    app.settle();
    app.expect(Role::RowHeader, "site");
    app.run(CommonCommand::Change(Change::Branches(When::Fitting)));
    says(&mut app, "site, on branch main");
}
