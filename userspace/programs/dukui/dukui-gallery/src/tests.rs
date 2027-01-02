// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pages run headless: each one checked and pictured, the command
//! line, and a page keeping its state.

use std::fs;
use std::path::Path;

use dukui::Idiom;
use dukui::Standard;
use dukui::access::{Action, Role};
use dukui::format;
use dukui::layout::Vector;
use dukui::style::Scheme;
use dukui::testing::{Explore, Modifiers, TestApp, Variants};
use dukui::widget::Direction;

use super::code::PLACES;
use super::window::app;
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
fn the_window_is_titled_with_the_gallerys_name() {
    let mut app = TestApp::new(app(PageName::Welcome));
    assert_eq!(app.window(0).title(), "DukUI Gallery");
}

#[test]
fn every_page_is_accessible() {
    for page in PageName::ALL {
        let mut app = TestApp::new(app(page));
        app.set_idiom(Idiom::Couch);
        app.resize(900, 1600);
        app.check_accessibility();
    }
}

#[test]
fn every_page_looks_as_pictured() {
    let light = Variants::one(Scheme::Light, 100, Direction::LeftToRight);
    for page in PageName::ALL {
        let mut app = TestApp::new(app(page));
        app.resize(800, 900);
        app.snapshot(page.slug());
        app.snapshot_in(page.slug(), light.as_checksums());
        let title = format::in_words(&page.title());
        let top = app.find(Role::Heading, &title).place();
        app.turn_wheel(Role::Heading, &title, 1_000.0, Modifiers::NONE);
        app.settle();
        if app.find(Role::Heading, &title).place() != top {
            app.snapshot(&format!("{}-end", page.slug()));
        }
    }
}

/// What the kit exports and a page cannot show, as it shows nothing by itself.
const SHOW_NOTHING: [&str; 6] = [
    // What a command copies: the page of lists calls it there.
    "table_copy",
    // An app's own layout, which looks as the app has it.
    "layout",
    // What holds a part of a window, as each page of the gallery is one.
    "part",
    "sample_rows",
    "span",
    "subscriptions",
];

/// The names in the braces after each `begins` in `source`.
fn listed<'a>(source: &'a str, begins: &str) -> Vec<&'a str> {
    let lists = source.split(begins).skip(1);
    let names = lists.filter_map(|rest| rest.strip_prefix("::{")?.split('}').next());
    names.flat_map(|names| names.split(',')).map(str::trim).collect()
}

/// The macros that the files below `folder` export.
fn macros(folder: &Path, names: &mut Vec<String>) {
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            macros(&path, names);
        } else if path.extension().is_some_and(|end| end == "rs") {
            let source = fs::read_to_string(&path).unwrap();
            let exported = source.split("#[macro_export]").skip(1);
            let named =
                exported.filter_map(|rest| rest.split_once("macro_rules! ")?.1.split(' ').next());
            names.extend(named.filter(|name| !name.starts_with("__")).map(str::to_owned));
        }
    }
}

/// What the kit gives an app to show, as its source lists it: the functions
/// that it exports, those that an app names with their module, and the macros.
fn public_controls() -> Vec<String> {
    const GROUPS: [&str; 6] = ["collection", "controls", "dialog", "gesture", "layout", "popover"];
    const MODULES: [&str; 3] = ["chart", "layout", "menu"];
    let (kit, prelude) =
        (include_str!("../../dukui/src/lib.rs"), include_str!("../../dukui/src/prelude.rs"));
    let exported = GROUPS.iter().flat_map(|group| listed(kit, &format!("\npub use {group}")));
    let named = MODULES.iter().flat_map(|one| listed(prelude, &format!("\npub use crate::{one}")));
    let is_function = |name: &&str| name.starts_with(|first: char| first.is_ascii_lowercase());
    let mut all: Vec<_> = exported.chain(named).filter(is_function).map(str::to_owned).collect();
    // The last is one of the menus that every app has.
    all.extend(["icon", "window"].map(str::to_owned));
    macros(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../dukui/src"), &mut all);
    all.sort();
    all.dedup();
    all.retain(|name| !SHOW_NOTHING.contains(&name.as_str()));
    all
}

/// A control that is new in the kit needs a place on a page: write a `shown`
/// for it where it belongs.
#[test]
fn every_public_control_has_a_place() {
    let controls = public_controls();
    for one in ["range_slider", "bar_mark", "check_item", "grid_auto", "status_bar"] {
        assert!(controls.iter().any(|name| name == one), "{one} is not in {controls:?}");
    }
    let has_a_place = |control: &String| PLACES.iter().any(|place| place.uses(control));
    let without: Vec<_> = controls.into_iter().filter(|one| !has_a_place(one)).collect();
    assert_eq!(without, [""; 0], "no page of the gallery shows these");
}

#[test]
fn every_caption_on_a_page_opens_its_own_code() {
    let mut captions: Vec<_> = PLACES.iter().map(|place| place.caption).collect();
    captions.sort_unstable();
    let all = captions.len();
    captions.dedup();
    assert_eq!(captions.len(), all, "two places have one caption");
    for page in PageName::ALL {
        let mut app = TestApp::new(app(page));
        for place in PLACES.iter().filter(|place| place.page == page) {
            let caption = format::in_words(&place.words());
            app.expect(Role::Link, &format!("Code: {caption}"));
        }
    }
}

#[test]
fn a_control_is_found_by_its_name_and_shows_its_code() {
    let mut app = TestApp::new(app(PageName::Buttons));
    app.resize(800, 900);
    app.click(Role::SearchField, "Look for a control");
    app.type_text("range_slider");
    app.expect(Role::Heading, "Sliders and progress");
    app.expect_none(Role::ListItem, "Buttons");
    app.click(Role::Link, "Code: Range slider, at least one year apart");
    app.expect(Role::Link, "Hide code: Range slider, at least one year apart");
    app.snapshot("found");
    app.click(Role::SearchField, "Look for a control");
    app.type_text(" zebra");
    app.expect(Role::Heading, "Nothing found");
    app.press("Ctrl+A");
    app.press("Delete");
    app.expect(Role::Heading, "Buttons");
}

#[test]
fn the_first_page_leads_to_each_other() {
    let mut app = TestApp::new(app(PageName::Welcome));
    for page in PageName::ALL.into_iter().skip(1) {
        let title = format::in_words(&page.title());
        app.click(Role::Link, &title);
        app.expect(Role::Heading, &title);
        app.click(Role::ListItem, "Welcome");
    }
}

/// Also with text at twice its size, where a long caption has two lines.
#[test]
fn each_link_to_the_code_stands_beside_its_caption() {
    for direction in [Direction::LeftToRight, Direction::RightToLeft] {
        let mut app = TestApp::new(app(PageName::Buttons));
        app.set_direction(direction);
        app.set_text_size(200);
        app.resize(1000, 900);
        let mut widths = Vec::new();
        for place in PLACES.iter().filter(|place| place.page == PageName::Buttons) {
            let words = format::in_words(&place.words());
            let caption = app.find(Role::Label, &words).place().unwrap();
            let link = app.find(Role::Link, &format!("Code: {words}")).place().unwrap();
            assert!(link[1] < caption[1] + caption[3] && caption[1] < link[1] + link[3], "{words}");
            widths.push(link[2]);
        }
        // Each side stands on a whole pixel.
        let is_whole = |width: &i32| (width - widths[0]).abs() <= 1;
        assert!(widths.iter().all(is_whole), "one is cut: {widths:?}");
    }
}

#[test]
fn every_view_of_files_looks_as_pictured() {
    let mut app = TestApp::new(app(PageName::Files));
    app.resize(800, 900);
    for view in ["List", "Details", "Tiles", "Content"] {
        app.click(Role::RadioButton, view);
        app.snapshot(&format!("files-{}", view.to_lowercase()));
    }
}

#[test]
fn a_scene_waits_under_its_cover_as_pictured() {
    let mut app = TestApp::new(app(PageName::Numbers));
    // The window opens at its own size, and only then takes another.
    app.settle();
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
fn the_code_of_a_sign_in_shows_in_its_sheet_and_goes_with_it() {
    let mut app = TestApp::new(app(PageName::Bars));
    app.click(Role::Button, "Sign In…");
    app.expect(Role::Label, "Code: W D J B hyphen M J H T");
    app.press("Escape");
    app.expect_none(Role::Label, "Code: W D J B hyphen M J H T");
}

#[test]
fn a_page_keeps_its_state() {
    let mut app = TestApp::new(app(PageName::Buttons));
    app.click(Role::Button, "Home");
    app.click(Role::ListItem, "Text");
    app.click(Role::ListItem, "Buttons");
    app.expect(Role::Label, "Pressed 1 times");
}

/// The heading of a page is what one sees first, also where one scrolled on the
/// page before.
#[test]
fn a_page_opens_at_its_top() {
    let mut app = TestApp::new(app(PageName::Buttons));
    let top = |app: &mut TestApp, name: &str| app.find(Role::Heading, name).place().unwrap()[1];
    let first = top(&mut app, "Buttons");
    app.scroll(Role::Heading, "Buttons", Vector::new(0.0, 200.0));
    assert!(top(&mut app, "Buttons") < first);
    app.click(Role::ListItem, "Text");
    assert_eq!(top(&mut app, "Text"), first);
}

#[test]
fn the_mistake_in_the_code_is_found_and_corrected() {
    let mut app = TestApp::new(app(PageName::Code));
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
fn a_part_of_two_versions_is_left_and_taken_by_its_box() {
    let mut app = TestApp::new(app(PageName::Code));
    app.resize(1400, 1600);
    assert!(app.find(Role::CheckBox, "fn rest").is_checked());
    app.click(Role::CheckBox, "fn rest");
    assert!(!app.find(Role::CheckBox, "fn rest").is_checked());
    assert!(app.find(Role::CheckBox, "fn race").is_checked());
    app.click(Role::Button, "Close");
    app.expect_none(Role::Label, "Is an hour not too long for a nap?");
    // The window is wide enough for both sides.
    let mut both = app.within(Role::List, "Both versions");
    let mut place = |name: &str| both.find_containing(Role::ListItem, name).place().unwrap();
    let (old, new) = (place("Line 4, removed"), place("Line 4, added"));
    assert!(old[1] == new[1] && old[0] + old[2] <= new[0], "{old:?} {new:?}");
}

#[test]
fn a_place_of_a_merge_takes_both_sides_and_the_result_has_them() {
    let mut app = TestApp::new(app(PageName::Code));
    app.resize(1400, 2600);
    app.settle();
    let mut merge = app.within(Role::Group, "The merge");
    merge.expect(Role::Label, "Place 1 of 2 needs you");
    merge.find(Role::Button, "Both").perform(Action::Default);
    let mut merge = app.within(Role::Group, "The merge");
    merge.expect(Role::Button, "Both, taken");
    let result = merge.find(Role::TextField, "Result").value();
    assert!(result.contains("Moon::tonight()") && result.contains("harbor.is_open()"), "{result}");
}

#[test]
fn a_text_to_read_goes_to_a_heading_and_finds_words() {
    let mut app = TestApp::new(app(PageName::Reading));
    app.click(Role::Link, "Maps on your computer");
    app.expect(Role::Heading, "Maps on your computer");
    app.click(Role::SearchField, "Look for");
    app.type_text("lake");
    app.expect(Role::Label, "1 of 7");
    app.click(Role::Button, "Next");
    app.expect(Role::Label, "2 of 7");
}

#[test]
fn a_letter_asks_before_its_picture_is_fetched() {
    let mut app = TestApp::new(app(PageName::Reading));
    app.settle();
    assert_eq!(app.take_asked_web_pictures(), Vec::<String>::new());
    app.click(Role::Button, "Load Pictures from the Web");
    app.settle();
    assert_eq!(app.take_asked_web_pictures().len(), 1);
}

#[test]
fn a_ball_that_no_paddle_meets_ends_the_game() {
    let mut app = TestApp::new(app(PageName::Games));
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
    let mut app = TestApp::new(app(PageName::Games));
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
    let mut gallery = TestApp::new(app(page));
    what(&mut gallery);
    let recording = gallery.recording();
    drop(gallery);
    let played = TestApp::new(app(page)).replay(&recording);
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
    let mut app = TestApp::new(app(PageName::Containers));
    app.click(Role::Image, "Hills under a sky");
    app.press("Ctrl+=");
    assert_eq!(app.find(Role::Group, "Zoom").value(), "141%");
    app.press("Escape");
    app.expect_none(Role::Group, "Zoom");
}

#[test]
fn the_part_to_keep_follows_the_keys() {
    let mut app = TestApp::new(app(PageName::Drawing));
    app.find(Role::Group, "Part to keep").perform(Action::Focus);
    app.press("Ctrl+Right");
    assert_eq!(app.find(Role::Slider, "Left edge").value(), "70");
}
