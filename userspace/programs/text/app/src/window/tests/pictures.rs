// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A picture of each window of drawings 01 and 04 to 10, in
//! `tests/golden`. No parser runs in a test, so the text has no colors.

use dukui::testing::{Direction, Variants};

use dukui::style::Scheme;

use dukui::FileSaving;

use super::system::{CONFIG, answer, nope, save_checked, ssh, sshd_config};
use super::*;
use crate::page::Sides;

const SERVICE: &str = "# The shop's web server\nservice_version = 3\nname = \"web\"\n\
    discription = \"The shop\"\n\
    command = [\"/applications/shop/bin/serve\", \"--port\", \"8080\"]\naccount = \"shop\"\n\n\
    [ready]\nwhen = \"port\"\nmost = 30\n\n[stop]\nwait = \"30\"\n\n[health]\nevery = \"20s\"\n";

const SCHEMA: &str = r#"{
  "type": "object",
  "additionalProperties": false,
  "properties": {
    "$schema": {},
    "service_version": { "type": "integer" },
    "name": { "type": "string" },
    "description": { "type": "string" },
    "command": { "type": "array" },
    "account": {
      "type": "string",
      "description": "The account the service runs as. Without it Dukovo makes one for this service alone."
    },
    "ready": { "type": "object" },
    "stop": { "type": "object", "properties": { "wait": { "type": "integer" } } },
    "health": { "type": "object" }
  }
}"#;

/// The window of drawing 01: a file with two mistakes, in a folder with others.
fn service(width: u32, height: u32) -> (TestApp, TestFolder) {
    let mut app = editor();
    let folder = app.test_folder();
    let files = [
        folder.file("web.toml", SERVICE),
        folder.file("colors.json", "{}\n"),
        folder.file("Lake trip.md", "# Lake trip\n"),
        folder.file("Groceries.txt", "Milk\n"),
    ];
    let schema = folder.file("service.json", SCHEMA);
    open(&mut app, &files[0]);
    app.resize(width, height);
    app.run(EditorCommand::ChooseSchema);
    app.answer_file_chooser([schema.path()]);
    app.advance(Duration::from_millis(400));
    wait_for(&mut app, "2 mistakes", |app| app.has(Role::Button, "List of what is wrong"));
    (app, folder)
}

#[test]
fn the_window_with_a_file_that_has_two_mistakes() {
    let (mut app, _folder) = service(1000, 620);
    app.click(Role::Button, "List of what is wrong");
    let at = SERVICE.find("account").unwrap();
    app.run(EditorCommand::GoTo(at..at));
    app.press("Ctrl+F1");
    app.settle();
    app.snapshot_in("window", Variants::SCHEMES);
}

#[test]
fn the_window_when_it_is_narrow() {
    let (mut app, _folder) = service(420, 560);
    app.click(Role::Button, "List of what is wrong");
    app.settle();
    app.snapshot("narrow");
}

#[test]
fn the_window_with_large_letters_and_from_right_to_left() {
    let (mut app, _folder) = service(1000, 620);
    app.click(Role::Button, "List of what is wrong");
    app.settle();
    app.snapshot_in("large", Variants::one(Scheme::Dark, 200, Direction::LeftToRight));
    app.settle();
    app.snapshot_in("rtl", Variants::one(Scheme::Dark, 100, Direction::RightToLeft));
}

#[test]
fn the_find_bar() {
    let (mut app, _folder, _file) = editor_of("shop.toml", "port = 1\nother_port = 2\nPort = 3\n");
    app.run(EditorCommand::Find);
    app.type_text("port");
    app.settle();
    app.snapshot("find");
}

#[test]
fn the_page_of_a_markdown_text_beside_it_and_alone() {
    let (mut app, _folder, _file) = super::page::trip(Sides::Both);
    app.press("Ctrl+End");
    app.press("Left");
    app.settle();
    app.snapshot_in("page-both", Variants::SCHEMES);
    app.resize(420, 560);
    app.settle();
    app.snapshot("page-narrow");
    app.resize(900, 640);
    app.run(EditorCommand::ShowSides(Sides::Page));
    app.press("Ctrl+F");
    app.type_text("the");
    app.settle();
    app.snapshot("page-alone");
}

#[test]
fn the_menus_of_the_command_bar_and_of_the_foot() {
    let (mut app, _folder) = service(1000, 620);
    for (menu, name) in [
        ("File", "menu-file"),
        ("Edit", "menu-edit"),
        ("View", "menu-view"),
        ("TOML: service.json", "menu-kind"),
        ("UTF-8", "menu-encoding"),
        ("LF", "menu-ending"),
        ("4 spaces", "menu-indent"),
    ] {
        app.click(Role::PopupButton, menu);
        app.settle();
        app.snapshot(name);
        app.press("Escape");
    }
}

#[test]
fn a_file_of_the_systems() {
    let broken = CONFIG.replace("Authentication no", "Authentication nope");
    let (mut app, _folder, _file) = sshd_config(FileSaving::AsAdministrator);
    app.resize(750, 420);
    app.press("Ctrl+A");
    app.type_text(&broken);
    app.settle();
    app.snapshot("system-file");
    save_checked(&mut app, Ok(nope()));
    app.snapshot("system-would-not-start");
    app.click(Role::Button, "Save anyway…");
    answer(&mut app, Ok(()));
    app.settle();
    app.snapshot("system-saved");
}

#[test]
fn a_log_that_is_followed_and_a_file_that_is_huge() {
    let lines = "2026-12-26 09:40:02 INFO  web: GET /basket 200 in 12 ms\n".repeat(60);
    let mut app = editor_on(ssh());
    let folder = app.test_folder();
    open(&mut app, &folder.file("shop.log", lines));
    app.run(EditorCommand::Follow(true));
    app.settle();
    app.snapshot("following");
    let huge = folder.file("access.log", "");
    fs::File::options().write(true).open(huge.path()).unwrap().set_len(3_100_000_000).unwrap();
    app.open_files([&huge]);
    app.window(1);
    wait_for(&mut app, "the question", |app| app.has(Role::Button, "The end"));
    app.settle();
    app.snapshot("huge");
}

#[test]
fn the_preferences() {
    let mut app = editor();
    app.run_standard(dukui::Standard::Preferences);
    app.window(1);
    app.resize(560, 560);
    app.settle();
    app.snapshot_in("preferences", Variants::SCHEMES);
}

#[test]
fn what_a_client_changed_is_marked_beside_its_lines_and_said_in_the_foot() {
    let (mut app, _folder, _file) =
        super::clients::shared_file("colors.json", super::clients::COLORS);
    super::clients::change_colors(&mut app);
    app.settle();
    app.snapshot("client");
}
