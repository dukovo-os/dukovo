// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The page of a Markdown text, beside it and alone.

use dukui::Edit;
use dukui::access::Action;
use dukui::layout::Vector;

use super::*;
use crate::page::Sides;

pub(super) const TRIP: &str = "# Lake trip\n\n\
    Leave Friday after four. Bring the **blue** tent, not the green one, which still has the \
    hole from last year.\n\n\
    ## To pack\n\n\
    - [x] Duke's bed\n- [x] The small stove\n- [ ] A map, [the paper one](map.md)\n\n\
    ## Who drives\n\n\
    | There | Back |\n|-------|------|\n| Dana  | me   |\n";

/// The editor with `Lake trip.md`, and with a map beside it.
pub(super) fn trip(sides: Sides) -> (TestApp, TestFolder, TestFile) {
    let (mut app, folder, file) = editor_of("Lake trip.md", TRIP);
    folder.file("map.md", "# The map\n");
    app.run(EditorCommand::ShowSides(sides));
    app.settle();
    (app, folder, file)
}

const PAGE: &str = "Page of Lake trip.md";

#[test]
fn the_page_comes_and_goes_beside_the_text_which_stays_as_it_is() {
    let (mut app, _folder, _file) = editor_of("Lake trip.md", TRIP);
    app.expect_none(Role::Document, PAGE);
    app.press("Down");
    app.press("Down");
    app.type_text("Soon. ");
    app.press("Alt+Shift+P");
    app.expect(Role::Document, PAGE);
    app.type_text("Very soon. ");
    assert!(text(&mut app).contains("Soon. Very soon. Leave Friday"));
    app.find(Role::Document, PAGE).find_containing(Role::Label, "Soon. Very soon. Leave");
    app.press("Alt+Shift+P");
    app.expect_none(Role::Document, PAGE);
    app.press("Ctrl+Z");
    app.press("Ctrl+Z");
    assert_eq!(text(&mut app), TRIP);
}

#[test]
fn a_box_ticked_in_the_page_changes_the_text_and_can_be_undone() {
    for sides in [Sides::Both, Sides::Page] {
        let (mut app, _folder, file) = trip(sides);
        let name = "A map, the paper one";
        assert!(!app.find(Role::CheckBox, name).is_checked());
        app.find(Role::CheckBox, name).perform(Action::Default);
        assert!(app.find(Role::CheckBox, name).is_checked());
        save(&mut app);
        let ticked = TRIP.replace("[ ]", "[x]");
        assert_eq!(fs::read_to_string(file.path()).unwrap(), ticked);
        app.run_standard(dukui::Standard::Undo);
        assert!(!app.find(Role::CheckBox, name).is_checked());
    }
}

#[test]
fn a_text_that_is_only_read_has_no_boxes_to_tick() {
    let (mut app, _folder, _file) = trip(Sides::Both);
    app.run(EditorCommand::OnlyReading(true));
    app.expect_none(Role::CheckBox, "Duke's bed");
}

#[test]
fn a_link_opens_the_file_beside_the_text() {
    let (mut app, _folder, _file) = trip(Sides::Page);
    app.click(Role::Link, "the paper one");
    wait_for(&mut app, "the map", |app| app.windows() == 2);
    app.window(1);
    is_read(&mut app);
    // The next file shows as the last one was left.
    app.expect(Role::Document, "Page of map.md");
}

#[test]
fn a_link_to_no_file_says_so() {
    let (mut app, folder, _file) = trip(Sides::Page);
    fs::remove_file(folder.path().join("map.md")).unwrap();
    app.click(Role::Link, "the paper one");
    let note = "There is no file “map.md” there.";
    wait_for(&mut app, note, |app| app.note().is_some_and(|shown| shown.text.contains(note)));
    assert_eq!(app.windows(), 1);
}

#[test]
fn a_link_to_a_file_that_is_open_shows_its_window_whichever_way_it_goes() {
    let prefs = Prefs { opens_in: OpensIn::Window, ..Prefs::default() };
    let mut app = editor_with(prefs);
    let folder = app.test_folder();
    let name = folder.path().file_name().unwrap().to_string_lossy().into_owned();
    open(&mut app, &folder.file("map.md", "# The map\n"));
    folder.file("new.md", "# New\n");
    let links =
        format!("[one](map.md), [two](./map.md), [three](../{name}/map.md), [four](new.md)\n");
    open(&mut app, &folder.file("Plan.md", links));
    app.window(1);
    app.run(EditorCommand::ShowSides(Sides::Page));
    for link in ["one", "two", "three", "four"] {
        app.window(1);
        app.click(Role::Link, link);
    }
    wait_for(&mut app, "the last one", |app| {
        (0..app.windows()).any(|at| app.window(at).title().contains("new.md"))
    });
    assert_eq!(app.windows(), 3);
}

#[test]
fn a_picture_beside_the_text_shows_and_one_on_the_web_says_why_it_does_not() {
    let (mut app, folder, file) = editor_of("Lake trip.md", "");
    let square = "<svg xmlns='http://www.w3.org/2000/svg' width='80' height='50'>\
                  <rect width='80' height='50' fill='red'/></svg>";
    folder.file("lake.svg", square);
    let pictures = "![The lake](./lake.svg)\n\n![The way](https://a.example/way.png)\n\nEnd\n";
    file.write(pictures);
    app.run(EditorCommand::ShowSides(Sides::Page));
    let why = "This picture is on the web, so it isn't loaded here.";
    wait_for(&mut app, "the picture", |app| {
        let has_it = app.has(Role::Image, "The lake") && app.has(Role::Image, "The way");
        has_it && {
            let top = |place: Option<[i32; 4]>| place.expect("it is in view")[1];
            let lake = top(app.find(Role::Image, "The lake").place());
            top(app.find(Role::Image, "The way").place()) > lake + 50
        }
    });
    assert_eq!(app.find(Role::Image, "The way").description(), why);
}

#[test]
fn how_a_text_was_left_is_how_the_next_opens_but_a_new_one_shows_its_text() {
    let (app, _folder, file) = trip(Sides::Page);
    let mut app = app.restarted(Ending::Quit, crate::app());
    app.settle();
    app.expect_none(Role::Document, "Page of Untitled");
    open(&mut app, &file);
    app.expect(Role::Document, PAGE);
    app.click(Role::ToggleButton, "Text");
    app.expect_none(Role::Document, PAGE);
    assert_eq!(app.stored::<Kept>().sides, Sides::Text);
}

#[test]
fn only_markdown_has_a_page() {
    let (mut app, _folder, _file) = editor_of("notes.txt", TRIP);
    app.press("Alt+Shift+P");
    app.expect_none(Role::Document, "Page of notes.txt");
    app.expect_none(Role::ToggleButton, "Both");
    app.click(Role::PopupButton, "Plain text");
    app.click(Role::RadioMenuItem, "Markdown");
    app.click(Role::ToggleButton, "Both");
    app.expect(Role::Document, "Page of notes.txt");
}

/// A diary of 100 days, each of four lines.
fn diary() -> String {
    let days = |day: usize| format!("## Day {day}\n\nRow to the island and back.\n\n");
    (0..100).map(days).collect()
}

/// The first day whose heading shows in the page.
fn first_day(app: &mut TestApp) -> usize {
    let headings = app.names(Role::Heading);
    let days = headings.iter().filter_map(|name| name.strip_prefix("Day ")?.parse().ok());
    days.min().unwrap_or(0)
}

#[test]
fn the_page_alone_keeps_the_place_and_finds_words() {
    let (mut app, _folder, _file) = editor_of("Diary.md", diary());
    app.scroll(Role::TextField, "Text of Diary.md", Vector::new(0.0, 3_000.0));
    app.advance(Duration::from_secs(1));
    app.run(EditorCommand::ShowSides(Sides::Page));
    let day = first_day(&mut app);
    assert!((20..60).contains(&day), "the page begins near where the text did: {day}");
    app.press("Ctrl+F");
    app.type_text("day 9");
    app.expect(Role::Label, "1 of 11");
    app.press("Enter");
    app.press("F3");
    app.expect(Role::Label, "3 of 11");
    app.press("Shift+F3");
    app.expect(Role::Label, "2 of 11");
    // Undo in the page is that of the text, in which the place stays.
    app.run(EditorCommand::Edit(Edit::replace(0..0, "# Diary\n\n")));
    app.expect(Role::Label, "2 of 11");
    app.press("Ctrl+A");
    app.type_text("nowhere");
    app.expect(Role::Label, "Not found");
    app.press("Escape");
    app.expect_none(Role::Label, "Not found");
    app.expect(Role::Document, "Page of Diary.md");
}

/// The day that the text begins with in view, which the page then does.
fn first_day_of_text(app: &mut TestApp) -> usize {
    app.advance(Duration::from_secs(1));
    app.run(EditorCommand::ShowSides(Sides::Page));
    first_day(app)
}

#[test]
fn a_place_in_the_text_comes_in_view_wherever_the_page_was() {
    let (mut app, _folder, file) = editor_of("Diary.md", diary());
    app.run(EditorCommand::ShowSides(Sides::Page));
    let day = diary().find("## Day 60").unwrap();
    app.run(EditorCommand::GoTo(day..day + 9));
    let shown = first_day_of_text(&mut app);
    assert!((30..=60).contains(&shown), "{shown}");

    // The next one opens as this was left, and at a line.
    let mut app = app.restarted(Ending::Quit, crate::app());
    app.settle();
    app.open_file_at(&file, 4 * 60 + 1);
    wait_for(&mut app, "its window", |app| {
        (0..app.windows()).rev().any(|n| app.window(n).title().contains("Diary.md"))
    });
    is_read(&mut app);
    app.expect(Role::TextField, "Text of Diary.md");
    assert_eq!(app.find(Role::Button, "Go to line…").value(), "Ln 241, Col 1");
    let shown = first_day_of_text(&mut app);
    assert!((30..=60).contains(&shown), "{shown}");
}

#[test]
fn a_page_that_goes_with_the_kind_leaves_the_text_where_it_was() {
    let (mut app, _folder, _file) = editor_of("Diary.md", diary());
    app.run(EditorCommand::ShowSides(Sides::Page));
    app.scroll(Role::Document, "Page of Diary.md", Vector::new(0.0, 3_000.0));
    app.advance(Duration::from_secs(1));
    let day = first_day(&mut app);
    assert!(day > 10, "{day}");
    app.press("Ctrl+F");
    app.type_text("nowhere");
    app.run(EditorCommand::BeKind(Kind::Text));
    app.type_text("Once. ");
    assert!(text(&mut app).starts_with("Once. ## Day 0"), "the keyboard is the text's");
    app.press("Ctrl+Z");
    app.run(EditorCommand::BeKind(Kind::Markdown));
    app.expect_none(Role::Label, "Not found");
    app.expect(Role::Document, "Page of Diary.md");
}

#[test]
fn a_line_is_gone_to_from_the_page_too() {
    let (mut app, _folder, _file) = trip(Sides::Page);
    app.press("Ctrl+G");
    app.type_text("7");
    app.press("Enter");
    app.expect(Role::TextField, "Text of Lake trip.md");
    assert_eq!(app.find(Role::Button, "Go to line…").value(), "Ln 7, Col 1");
}

#[test]
fn a_text_that_is_too_long_has_no_page() {
    let long = "Row to the island and back, and over the hills.\n\n".repeat(220_000);
    let (mut app, _folder, _file) = editor_of("Diary.md", &long);
    app.expect(Role::ToggleButton, "Text");
    for sides in ["Both", "Page"] {
        assert!(!app.find(Role::ToggleButton, sides).is_enabled());
    }
}

#[test]
fn a_long_text_has_its_page_a_little_later_and_goes_on_with_what_is_written() {
    let long = "Row to the island and back.\n\n".repeat(4_000);
    let (mut app, _folder, _file) = editor_of("Diary.md", &long);
    app.run(EditorCommand::ShowPage(true));
    let page = "Page of Diary.md";
    wait_for(&mut app, "the page", |app| app.has(Role::Document, page));
    app.type_text("Once more: ");
    let first = "Once more: Row to the island and back.";
    wait_for(&mut app, "the new words", |app| app.has(Role::Label, first));
}

#[test]
fn the_page_of_a_very_long_text_follows_when_the_person_rests() {
    let long = "Row to the island and back, and over the hills.\n\n".repeat(25_000);
    let (mut app, _folder, _file) = editor_of("Diary.md", &long);
    app.run(EditorCommand::ShowPage(true));
    wait_for(&mut app, "the page", |app| app.has(Role::Document, "Page of Diary.md"));
    app.type_text("Once: ");
    let first = "Once: Row to the island and back, and over the hills.";
    app.expect_none(Role::Label, first);
    app.advance(Duration::from_millis(500));
    wait_for(&mut app, "the new words", |app| app.has(Role::Label, first));
}

#[test]
fn the_foot_says_how_many_words_prose_has() {
    let (mut app, _folder, _file) = editor_of("Diary.md", "# Today\n\nRain.\n");
    app.expect(Role::Label, "2 words");
    app.type_text("All ");
    app.expect(Role::Label, "3 words");
    drop(app);
    // Those of a long text are counted once the person rests.
    let (mut app, _folder, _file) = editor_of("Diary.txt", "Rain again.\n".repeat(4_000));
    app.expect_none(Role::Label, "8,000 words");
    app.advance(Duration::from_millis(500));
    wait_for(&mut app, "the count", |app| app.has(Role::Label, "8,000 words"));
    drop(app);
    let (mut app, _folder, _file) = editor_of("server.toml", "port = 1\n");
    app.expect_none(Role::Label, "2 words");
}

#[test]
fn the_keys_of_what_the_view_menu_turns_on_and_off() {
    let (mut app, _folder, _file) = editor_of("server.toml", "port = 1\n");
    for wrapped in [true, false] {
        app.press("Alt+Z");
        app.press("F10");
        app.click(Role::PopupButton, "View");
        let item = app.find(Role::CheckMenuItem, "Wrap lines");
        assert_eq!(item.is_checked(), wrapped);
        app.press("Escape");
    }
}

#[test]
fn what_is_done_by_line_brings_the_text_back_beside_the_page() {
    let (mut app, _folder, _file) = trip(Sides::Page);
    app.expect_none(Role::TextField, "Text of Lake trip.md");
    app.run(EditorCommand::GoTo(2..6));
    app.expect(Role::TextField, "Text of Lake trip.md");
    app.type_text("River");
    assert!(text(&mut app).starts_with("# River trip"));
    // That is no choice of the person's.
    assert_eq!(app.stored::<Kept>().sides, Sides::Page);
}
