use std::time::Duration;

use dukui::DocState;
use dukui::TextDocument;
use dukui::access::Role;
use dukui::testing::TestApp;

use super::look::Block;
use super::*;

const TRIP: &str = "# Trip\n\nLeave on **Friday** at 6:40.\n\n- tickets\n- a warm coat\n";

#[test]
fn what_is_typed_is_saved_by_itself() {
    let mut app = TestApp::new(markdown());
    let file = app.open_document("trip.md", TRIP);
    app.expect(Role::Label, "10 words");
    app.click(Role::TextField, "Text");
    app.press("Ctrl+End");
    app.type_text("- a map");
    app.settle();
    app.expect(Role::Label, "12 words");
    assert_eq!(app.window(0).doc_state(), DocState::Edited);
    app.advance(Duration::from_secs(3));
    assert_eq!(file.bytes(), format!("{TRIP}- a map").as_bytes());
}

#[test]
fn an_undo_takes_what_was_typed_back() {
    let mut app = TestApp::new(markdown());
    app.click(Role::TextField, "Text");
    app.type_text("Monday");
    app.press("Ctrl+Z");
    app.settle();
    app.expect(Role::Label, "0 words");
    assert_eq!(app.window(0).document_bytes(), b"");
}

#[test]
fn a_recording_brings_the_page_back_as_it_was() {
    let days: String = (1..=80).map(|day| format!("## Day {day}\n\n")).collect();
    let mut app = TestApp::new(markdown());
    let file = app.open_document("trip.md", format!("{TRIP}{days}"));
    app.click(Role::TextField, "Text");
    app.press("Ctrl+End");
    app.type_text("- a map");
    app.advance(Duration::from_secs(3));
    assert!(file.bytes().ends_with(b"- a map"), "it saved itself");
    app.type_text(" of the lakes");
    app.press("Ctrl+Shift+Left");
    app.scroll(Role::Heading, "Trip", Vector::new(0.0, 600.0));
    app.settle();
    let last_day = app.find(Role::Heading, "Day 80").place();

    let recording = app.recording();
    drop((app, file));
    let mut app = TestApp::new(markdown());
    let played = app.replay(&recording);
    assert!(played.is_whole(), "{played}");
    assert_eq!(app.window(0).title(), "trip.md");
    assert_eq!(app.find(Role::Heading, "Day 80").place(), last_day);
    // The last word is selected, as it was.
    app.type_text("coast");
    let written = app.window(0).document_bytes();
    assert!(written.ends_with(b"- a map of the coast"));
    while !app.undo_names().is_empty() {
        app.press("Ctrl+Z");
    }
    assert_eq!(
        app.window(0).document_bytes(),
        format!("{TRIP}{days}").as_bytes()
    );
}

#[test]
fn a_page_is_known_by_its_first_heading() {
    let page = Page {
        text: "\n## Trip to the coast\nFriday".into(),
        ..Page::default()
    };
    assert_eq!(
        dukui::Document::begins_with(&page).as_deref(),
        Some("Trip to the coast")
    );
}

#[test]
fn a_file_keeps_its_encoding_until_a_character_is_not_in_it() {
    let mut app = TestApp::new(markdown());
    let file = app.open_document("menu.md", b"Caf\xE9\r\n");
    app.click(Role::TextField, "Text");
    app.press("Ctrl+End");
    app.type_text("cr\u{e8}me");
    app.press("Ctrl+S");
    app.settle();
    assert_eq!(file.bytes(), b"Caf\xE9\r\ncr\xE8me");
    app.type_text(" \u{2192}");
    app.press("Ctrl+S");
    app.settle();
    app.click(Role::Button, "Save as UTF-8");
    app.press("Ctrl+S");
    app.settle();
    assert_eq!(file.bytes(), "Caf\u{e9}\r\ncr\u{e8}me \u{2192}".as_bytes());
}

#[test]
fn the_page_shows_what_the_text_means() {
    let page = "# Trip\n\nLeave on **Friday**\nat *noon*, 2 * 3 of us\n- tickets\n\n#7 is ours";
    let blocks: Vec<Block> = look::blocks(TextDocument::from(page).lines()).collect();
    let paragraph = |words: &str| Block::Paragraph(words.into());
    let leave = paragraph("Leave on **Friday** at *noon*, 2 * 3 of us");
    let trip = Block::Heading(1, "Trip".into());
    assert_eq!(
        blocks,
        [
            trip,
            leave,
            Block::Item("tickets".into()),
            paragraph("#7 is ours")
        ]
    );

    let mut app = TestApp::new(markdown());
    app.open_document("trip.md", page);
    app.expect(Role::Heading, "Trip");
    app.expect(Role::Label, "Leave on Friday at noon, 2 * 3 of us");
    app.run(MarkdownCommand::ShowPage(false));
    app.expect_none(Role::Heading, "Trip");
}
