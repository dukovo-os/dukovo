// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! "Folders it works in" on an app's page, with a docd that the test plays.

use file_work::apps::Held;
use file_work::plan::Moment;
use launchers::permitted::Stands;

use super::installed::{Holds, WATER, plays};
use super::permissions::{app_of, its};
use super::storage::Docd;
use super::*;

const TAKE_BACK: &str = "Take back…";
const ASKS: &str = "Take “kite” back from Water?";

fn held(name: &str, in_place: bool) -> Held {
    let place = format!("/users/alex/code/{name}");
    Held {
        app: WATER.into(),
        path: place.clone(),
        place,
        folder: true,
        change: true,
        used: Moment(1_800_000_000, 0),
        open: false,
        in_place,
    }
}

/// The page of Water, which has `held` from a docd that says so, if it does.
fn on_water(held: Vec<Held>, says: bool) -> (Stage, Docd) {
    let folder = Folder::with("", "");
    let permissions = vec![its("files.in-place", Stands::Installed)];
    let apps = vec![app_of(WATER, "Water", permissions)];
    let _ = plays(&folder, Holds { apps, ..Holds::default() });
    let docd = Docd::listen(&folder.files().computer.docd, Vec::new());
    docd.has().held = held;
    docd.has().held_is_kept_back = !says;
    let mut stage = Stage::opened(folder);
    stage.go("Installed apps");
    stage.app.click(Role::Link, "Water");
    stage.app.settle();
    let asks = "Folders you let it work in";
    stage.until(|app| app.names(Role::CheckBox).iter().any(|name| name == asks));
    (stage, docd)
}

#[test]
fn a_folder_that_an_app_works_in_is_taken_back_on_its_page_after_a_question() {
    let held = vec![held("kite", true), held("plan.png", false)];
    let (mut stage, docd) = on_water(held, true);
    stage.until(|app| app.names(Role::Button).iter().any(|name| name == TAKE_BACK));
    stage.app.expect(Role::Heading, "Folders it works in");
    stage.app.expect(Role::Label, "kite");
    // What it was handed is on the page of default apps.
    stage.app.expect_none(Role::Label, "plan.png");
    stage.app.check_accessibility();
    stage.app.snapshot("installed-works-in");
    stage.app.click(Role::Button, TAKE_BACK);
    stage.app.settle();
    stage.app.expect(Role::Heading, ASKS);
    stage.app.find_containing(Role::Label, "Water closes first, with all that it started.");
    stage.app.check_accessibility();
    stage.app.snapshot("installed-take-back");
    stage.app.click(Role::Button, "Leave it");
    stage.app.settle();
    stage.app.expect_none(Role::Heading, ASKS);
    assert_eq!(docd.has().held.len(), 2);

    stage.app.click(Role::Button, TAKE_BACK);
    stage.app.settle();
    // docd does not answer before this lock is let go, as an app that is being
    // closed takes its time.
    let goes_on = docd.has();
    stage.app.click(Role::Button, "Take back");
    stage.app.expect(Role::Label, "The app is being closed");
    assert!(!stage.app.find(Role::Button, TAKE_BACK).is_enabled());
    drop(goes_on);
    stage.until(|app| !app.has(Role::Heading, "Folders it works in"));
    assert_eq!(docd.has().held.len(), 1, "what it was handed stays");
}

/// The page says that a folder is taken back once it is.
#[test]
fn a_folder_that_an_app_still_has_stays_on_its_page_and_can_be_taken_back_again() {
    let (mut stage, docd) = on_water(vec![held("kite", true)], true);
    docd.has().runs_on = true;
    stage.until(|app| app.names(Role::Button).iter().any(|name| name == TAKE_BACK));
    for runs_on in [true, false] {
        docd.has().runs_on = runs_on;
        stage.app.click(Role::Button, TAKE_BACK);
        stage.app.settle();
        stage.app.click(Role::Button, "Take back");
        if runs_on {
            let says = "The folder was not taken back: Some of the app is still running";
            stage.until(|app| app.names(Role::Alert).iter().any(|name| name.contains(says)));
            stage.until(|app| app.find(Role::Button, TAKE_BACK).is_enabled());
            stage.app.expect(Role::Label, "kite");
        }
    }
    stage.until(|app| !app.has(Role::Heading, "Folders it works in"));
}

#[test]
fn a_page_says_that_it_does_not_know_the_folders() {
    let (mut stage, _docd) = on_water(vec![held("kite", true)], false);
    stage.until(|app| app.has(Role::Heading, "Folders it works in"));
    stage.app.find_containing(Role::Label, "Which folders the app works in is not known");
    stage.app.expect_none(Role::Button, TAKE_BACK);
}

#[test]
fn an_app_that_works_in_no_folder_has_no_list_of_them() {
    let (mut stage, _docd) = on_water(Vec::new(), true);
    assert!(!stage.app.has(Role::Heading, "Folders it works in"));
}
