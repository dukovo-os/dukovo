// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pages run headless: each one checked and pictured, the command
//! line, and a page keeping its state.

use dukui::Idiom;
use dukui::access::Role;
use dukui::style::Scheme;
use dukui::testing::{Explore, TestApp, Variants};
use dukui::widget::Direction;

use super::window::Gallery;
use super::*;

fn words(arguments: &[&str]) -> Start {
    start(arguments.iter().map(ToString::to_string))
}

#[test]
fn page_opens_at_a_known_name_only() {
    assert_eq!(words(&["--page", "lists"]), Start::Open(PageName::Lists));
    assert_eq!(words(&["--page", "none"]), Start::Unknown("none".to_owned()));
    assert_eq!(words(&["--pages"]), Start::List);
}

/// Each page with the couch idiom's larger controls, as a finger needs.
#[test]
fn every_page_is_accessible() {
    for page in PageName::ALL {
        let mut app = TestApp::showing(Gallery::new(page));
        app.set_idiom(Idiom::Couch);
        app.resize(900, 1600);
        app.check_accessibility();
    }
}

#[test]
fn every_page_looks_as_pictured() {
    let light = Variants::one(Scheme::Light, 100, Direction::LeftToRight);
    let schemes = Variants::DEFAULT.union(light);
    for page in PageName::ALL {
        let mut app = TestApp::showing(Gallery::new(page));
        app.resize(800, 900);
        app.snapshot_in(page.slug(), schemes);
    }
}

#[test]
fn every_view_of_files_looks_as_pictured() {
    let mut app = TestApp::showing(Gallery::new(PageName::Files));
    app.resize(800, 900);
    for view in ["List", "Details", "Tiles", "Content"] {
        app.click(Role::RadioButton, view);
        app.snapshot(&format!("files-{}", view.to_lowercase()));
    }
}

#[test]
fn a_page_keeps_its_state() {
    let mut app = TestApp::showing(Gallery::new(PageName::Buttons));
    app.click(Role::Button, "Home");
    app.click(Role::ListItem, "Text");
    app.click(Role::ListItem, "Buttons");
    app.expect(Role::Label, "Pressed 1 times");
}

/// Does `what` on `page`, whose recording must play to its end in another
/// gallery, as `dukovo run --watch` has it do with each build.
#[track_caller]
fn plays_to_its_end(page: PageName, what: impl Fn(&mut TestApp)) {
    let mut app = TestApp::showing(Gallery::new(page));
    what(&mut app);
    let recording = app.recording();
    drop(app);
    let played = TestApp::showing(Gallery::new(page)).replay(&recording);
    assert!(played.is_whole(), "{}: {played}", page.slug());
}

#[test]
fn what_is_done_on_any_page_can_be_played_again() {
    for page in PageName::ALL {
        plays_to_its_end(page, |app| app.explore(Explore::steps(25)));
    }
    plays_to_its_end(PageName::Lists, |app| app.click(Role::ColumnHeader, "Name"));
}
