// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pages run headless: each one checked and pictured, the command
//! line, and a page keeping its state.

use dukui::Idiom;
use dukui::Standard;
use dukui::access::{Action, Role};
use dukui::style::Scheme;
use dukui::testing::{Explore, TestApp, Variants};
use dukui::widget::Direction;

use super::window::{Gallery, app};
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
fn a_scene_waits_under_its_cover_as_pictured() {
    let mut app = TestApp::showing(Gallery::new(PageName::Numbers));
    app.resize(800, 900);
    app.click(Role::Button, "Rest");
    assert!(app.find(Role::Button, "Walk on").has_focus());
    app.snapshot("numbers-cover");
    app.press("Enter");
    app.expect(Role::Heading, "You are at the top");
    app.click(Role::Button, "Rest");
    app.press("Escape");
    app.expect(Role::Heading, "You are at the top");
}

// ANCHOR: tabs
#[test]
fn another_gallery_opens_as_a_tab_and_moves_out() {
    let mut app = TestApp::new(app(PageName::Bars));
    app.click(Role::MenuItem, "Window");
    app.click(Role::MenuItem, "New Tab");
    assert_eq!(app.window(0).tabs(), [0, 1]);
    app.window(1);
    app.run_standard(Standard::MoveTabToNewWindow);
    assert_eq!(app.window(1).tabs(), [1]);
}
// ANCHOR_END: tabs

#[test]
fn a_page_keeps_its_state() {
    let mut app = TestApp::showing(Gallery::new(PageName::Buttons));
    app.click(Role::Button, "Home");
    app.click(Role::ListItem, "Text");
    app.click(Role::ListItem, "Buttons");
    app.expect(Role::Label, "Pressed 1 times");
}

#[test]
fn the_mistake_in_the_code_is_found_and_corrected() {
    let mut app = TestApp::showing(Gallery::new(PageName::Code));
    let code = |app: &mut TestApp| app.find(Role::TextField, "Source code").value();
    app.click(Role::TextField, "Source code");
    app.press("Ctrl+Home");
    app.press("F8");
    app.advance(std::time::Duration::from_secs(1));
    app.click(Role::Button, "Change it to “laps”");
    assert!(code(&mut app).contains("rest(laps);"));
    app.advance(std::time::Duration::from_secs(1));
    app.press("Ctrl+F");
    app.type_text("greyhound");
    app.expect(Role::Label, "1 of 1");
    app.press("Escape");
    app.type_text("whippet");
    assert_eq!(code(&mut app).lines().next(), Some("// Counts the laps of a whippet."));
}

#[test]
fn a_text_to_read_goes_to_a_heading_and_finds_words() {
    let mut app = TestApp::showing(Gallery::new(PageName::Reading));
    app.click(Role::Link, "Maps on your computer");
    app.expect(Role::Heading, "Maps on your computer");
    app.click(Role::SearchField, "Look for");
    app.type_text("lake");
    app.expect(Role::Label, "1 of 7");
    app.click(Role::Button, "Next");
    app.expect(Role::Label, "2 of 7");
}

#[test]
fn a_ball_that_no_paddle_meets_ends_the_game() {
    let mut app = TestApp::showing(Gallery::new(PageName::Games));
    let court =
        |met: &str| format!("A court with a ball and a paddle. The paddle met the ball {met}.");
    app.click(Role::CheckBox, "Play");
    app.advance_frames(90);
    app.expect(Role::Image, &court("1 time"));
    app.advance_frames(400);
    app.expect(Role::Image, &court("0 times"));
    app.expect(Role::CheckBox, "Play");
}

#[test]
fn a_card_goes_to_the_table_by_the_pointer_and_by_a_click() {
    let mut app = TestApp::showing(Gallery::new(PageName::Games));
    app.settle();
    let place = |app: &mut TestApp, card: &str| app.find(Role::Button, card).place().unwrap();
    let hand = place(&mut app, "Card 1");
    app.click(Role::Button, "Card 1");
    app.settle();
    let table = place(&mut app, "Card 1");
    assert!(table[1] < hand[1]);

    let [x, y, ..] = place(&mut app, "Card 4").map(f64::from);
    let up = f64::from(hand[1] - table[1]);
    app.press_at((x + 20.0, y + 20.0));
    app.drag_to((x + 20.0, y + 10.0));
    app.drag_to((x + 20.0, y + 20.0 - up));
    app.release_at((x + 20.0, y + 20.0 - up));
    app.settle();
    assert_eq!(place(&mut app, "Card 4")[1], table[1]);
    assert_eq!(place(&mut app, "Card 5")[1], hand[1], "the others stay");
    app.expect(Role::Label, "Points on the table: 500");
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

#[test]
fn a_picture_of_the_pager_opens_large_and_zooms() {
    let mut app = TestApp::showing(Gallery::new(PageName::Containers));
    app.click(Role::Image, "Hills under a sky");
    app.press("Ctrl+=");
    assert_eq!(app.find(Role::Group, "Zoom").value(), "141%");
    app.press("Escape");
    app.expect_none(Role::Group, "Zoom");
}

#[test]
fn the_part_to_keep_follows_the_keys() {
    let mut app = TestApp::showing(Gallery::new(PageName::Drawing));
    app.find(Role::Group, "Part to keep").perform(Action::Focus);
    app.press("Ctrl+Right");
    assert_eq!(app.find(Role::Slider, "Left edge").value(), "70");
}
