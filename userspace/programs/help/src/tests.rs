// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::path::Path;
use std::rc::Rc;

use dukui::access::Role;
use dukui::testing::TestApp;
use help_pack::Pack;
use help_pack::make::{Sources, pack};
use serde_json::json;

use super::app;

fn pages() -> Rc<Pack> {
    let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs");
    let from = Sources {
        handbook: &docs.join("handbook/src"),
        man: &docs.join("man"),
        answers: &docs.join("help/answers"),
    };
    Rc::new(Pack::read(pack(&from).expect("a pack")).expect("a pack that reads"))
}

fn at(page: Option<&str>) -> TestApp {
    TestApp::new(app(pages(), page.map(str::to_owned)))
}

#[test]
fn an_answer_shows_its_button_which_opens_its_page_of_settings() {
    let mut app = at(Some("free-room-on-a-disk"));
    app.expect(Role::Heading, "Free room on a drive");
    app.click(Role::Button, "Do it");
    assert_eq!(app.opened_settings(), ["storage".into()]);
}

#[test]
fn a_search_finds_a_page_that_opens_and_back_returns() {
    let mut app = at(None);
    assert!(!app.find(Role::Button, "Back").is_enabled());
    app.click(Role::SearchField, "Ask in your own words");
    app.type_text("deleted file back");
    app.expect(Role::Heading, "Results for “deleted file back”");
    app.click(Role::Link, "Get a deleted file back");
    app.expect(Role::Heading, "Get a deleted file back");
    app.press("Alt+Left");
    app.expect(Role::Heading, "Results for “deleted file back”");
    app.press("Alt+Right");
    app.expect(Role::Heading, "Get a deleted file back");
}

#[test]
fn a_topic_lists_its_pages_and_a_page_links_to_another() {
    let mut app = at(None);
    app.click(Role::ListItem, "Backups");
    app.click(Role::Link, "Updates, snapshots, backups and recovery");
    app.expect(Role::Heading, "Updates, snapshots, backups and recovery");
}

#[test]
fn a_man_page_opens_by_its_name() {
    let mut app = at(Some("backup(8)"));
    app.expect(Role::Heading, "backup(8)");
}

#[test]
fn the_window_as_drawn() {
    for (name, page) in [("start", None), ("answer", Some("get-a-deleted-file-back"))] {
        let mut app = at(page);
        app.resize(1024, 640);
        app.snapshot(name);
    }
}

#[test]
fn a_narrow_window_has_the_topics_above_the_page() {
    let mut app = at(Some("free-room-on-a-disk"));
    app.resize(480, 360);
    app.snapshot("narrow");
    app.expect(Role::ComboBox, "Show a topic");
    app.expect(Role::Heading, "Free room on a drive");
}

#[test]
fn every_part_is_used_with_the_keyboard_alone() {
    let mut app = at(None);
    app.press("Ctrl+F");
    app.type_text("wallpaper");
    app.expect(Role::Link, "Change the wallpaper");
    for _ in 0..3 {
        app.press("Tab");
    }
    app.press("Enter");
    app.expect(Role::Heading, "Change the wallpaper");
}

#[test]
fn a_client_runs_each_command_by_its_name_and_opens_no_page_of_settings() {
    let mut app = at(None);
    app.mcp_call("help.search", json!({ "value": "wallpaper" }));
    app.expect(Role::Heading, "Results for “wallpaper”");
    app.mcp_call("help.show", json!({ "value": "backups" }));
    app.expect(Role::Heading, "Backups");
    app.mcp_call("help.open-page", json!({ "value": "change-the-wallpaper" }));
    app.expect(Role::Heading, "Change the wallpaper");
    app.mcp_call("help.back", json!({}));
    app.expect(Role::Heading, "Backups");
    app.mcp_call("help.forward", json!({}));
    app.expect(Role::Heading, "Change the wallpaper");
    app.mcp_call("help.do-it", json!({}));
    assert!(app.opened_settings().is_empty());
}
