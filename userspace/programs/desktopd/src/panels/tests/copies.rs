// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The panel with what was copied, and what the desk asks of the window
//! server for it.

use std::sync::OnceLock;

use dukui::shell::{CopyState, Offer, Pasted, ShellCaret, ShellCopy, copied, edge};
use dukui_render::image::{Alpha, Image, ImageKind};

use super::*;

const ON: &str = r#"{"clipboard": {"history": true}}"#;
const SEARCH: &str = "Find a copy";

fn told(stage: &mut Stage, state: CopyState, number: u32, app: &str, kinds: u32) {
    let copy = ShellCopy { state, number, app: app.into(), kinds };
    stage.app.tell_shell(ShellEvent::Copy(copy));
}

/// Has `app` copy `parts` as `number`.
fn copy(stage: &mut Stage, number: u32, app: &str, parts: &[(u32, &[u8])]) {
    stage.app.set_copied(parts.iter().map(|(kind, bytes)| (*kind, bytes.to_vec())));
    let kinds = parts.iter().fold(0, |all, (kind, _)| all | kind);
    told(stage, CopyState::Held, number, app, kinds);
    stage.app.settle();
}

fn words(stage: &mut Stage, number: u32, app: &str, words: &str) {
    copy(stage, number, app, &[(copied::TEXT, words.as_bytes())]);
}

fn minutes(minutes: u64) -> Duration {
    Duration::from_mins(minutes)
}

/// A PNG of a hill under an evening sky.
fn photo() -> &'static [u8] {
    static PHOTO: OnceLock<Vec<u8>> = OnceLock::new();
    PHOTO.get_or_init(|| {
        let (width, height) = (640_u16, 360_u16);
        let pixel = |at: u32| {
            let (x, y) = (at % u32::from(width), at / u32::from(width));
            let hill = 200 + x.abs_diff(400) * x.abs_diff(400) / 900;
            let down = (y / 3) as u8;
            if y > hill { [30, 80, 60, 255] } else { [40 + down, 70 + down, 140, 255] }
        };
        let pixels = (0..u32::from(width) * u32::from(height)).flat_map(pixel).collect();
        Image::new(width, height, pixels, Alpha::Straight).unwrap().encode(ImageKind::Png).unwrap()
    })
}

/// A desktop on which a few things were copied: from the web, a photo, a
/// note, and a command last.
fn filled() -> Stage {
    let mut stage = Stage::with(ON);
    words(&mut stage, 1, "web", "192.168.1.40");
    stage.app.advance(minutes(60));
    copy(&mut stage, 2, "photos", &[(copied::PICTURE, photo())]);
    stage.app.advance(minutes(46));
    let note = "The gate code changes on the first of every month. Ask at the desk if yours stops working.";
    copy(&mut stage, 3, "notes", &[(copied::TEXT, note.as_bytes()), (copied::RICH, b"<b>The")]);
    stage.app.advance(minutes(12));
    words(&mut stage, 4, "terminal", "service restart sshd");
    stage.app.advance(minutes(2));
    stage
}

/// Opens the panel with its key, for the test to go on with it.
fn open(stage: &mut Stage) {
    stage.key(ShellKeyKind::Clipboard, 0);
    stage.app.settle();
    stage.app.window(2);
    stage.app.settle();
    stage.asked();
}

/// [`opened`], with what the reader was told as it opened still to be heard.
fn opened_heard() -> Stage {
    let mut stage = filled();
    stage.key(ShellKeyKind::Clipboard, 0);
    stage.app.settle();
    stage.app.window(2);
    stage
}

fn opened() -> Stage {
    let mut stage = filled();
    open(&mut stage);
    stage
}

/// The first words of the copies that show, as the reader has them.
fn rows(stage: &mut Stage) -> Vec<String> {
    stage.app.settle();
    let names = stage.app.find(Role::Window, "org.dukovo.desktop").items();
    let first = |name: &String| name.split([',', ' ']).next().unwrap_or_default().to_owned();
    names.iter().map(first).collect()
}

/// The one paste that was asked for.
fn pasted(stage: &mut Stage) -> Arc<Offer> {
    let asked = stage.asked();
    let [ShellRequest::Paste(offer)] = &asked[..] else { panic!("{asked:?}") };
    Arc::clone(offer)
}

fn answer(stage: &mut Stage, how: Pasted) {
    stage.app.tell_shell(ShellEvent::Pasted(how));
}

fn text_of(offer: &Offer) -> String {
    String::from_utf8(offer.bytes("text/plain;charset=utf-8").unwrap().get().to_vec()).unwrap()
}

#[test]
fn the_first_time_the_panel_says_what_it_is_and_turns_it_on() {
    pictures("copies-first", || Stage::with("{}"), open);
    let mut stage = Stage::with("{}");
    words(&mut stage, 1, "notes", "before");
    open(&mut stage);
    stage.app.click(Role::Button, "Turn it on");
    assert_eq!(stage.settings()["clipboard"]["history"], true);
    assert!(stage.app.find(Role::SearchField, SEARCH).has_focus());
    stage.app.expect(Role::Label, "What you copy from now on shows here.");
    words(&mut stage, 2, "notes", "one");
    assert_eq!(rows(&mut stage), ["one"]);
}

#[test]
fn what_is_off_for_everyone_has_no_button_to_turn_it_on() {
    let fixed = r##"{"fixed": ["clipboard.history"], "wallpaper": {"picture": "#102a4c"}}"##;
    let mut stage = Stage::made("{}", |home| {
        crate::first_time::shown(home).unwrap();
        fs::write(home.join("system.json"), fixed).unwrap();
    });
    open(&mut stage);
    stage.app.expect_none(Role::Button, "Turn it on");
    stage.app.expect(Role::Label, "It is turned off for everyone on this computer.");
}

#[test]
fn the_panel_shows_what_was_copied_with_its_app_and_when() {
    pictures("copies", filled_with_pin, |_| {});
    let mut stage = opened();
    for name in [
        "service restart sshd, from Terminal, 2 minutes ago",
        "Picture, 640 × 360, from Photos, 1 hour ago",
        "192.168.1.40, from Web, 2 hours ago",
    ] {
        stage.app.find(Role::ListItem, name);
    }
}

/// [`opened`] with the oldest copy pinned and a secret left out.
fn filled_with_pin() -> Stage {
    let mut stage = opened();
    (0..3).for_each(|_| stage.app.press("Down"));
    stage.app.type_text("p");
    (0..3).for_each(|_| stage.app.press("Up"));
    told(&mut stage, CopyState::Hidden, 0, "", 0);
    stage.app.settle();
    stage
}

#[test]
fn a_right_press_offers_all_that_can_be_done_with_a_copy() {
    pictures("copies-menu", opened, |stage| {
        stage.app.press("Shift+F10");
        stage.app.settle();
    });
    let mut stage = opened();
    stage.app.press("Shift+F10");
    stage.app.settle();
    for line in ["Paste", "Paste as plain text", "Copy", "Pin", "Remove", "Clear all"] {
        stage.app.find(Role::MenuItem, line);
    }
    stage.app.press("Escape");
    // A picture has no plain text.
    (0..2).for_each(|_| stage.app.press("Down"));
    stage.app.press("Shift+F10");
    stage.app.settle();
    stage.app.find(Role::MenuItem, "Paste");
    stage.app.expect_none(Role::MenuItem, "Paste as plain text");
}

#[test]
fn enter_pastes_the_chosen_copy_once_and_the_panel_closes_when_it_is_pasted() {
    let mut stage = opened();
    stage.app.press("Down");
    assert!(stage.said().starts_with("The gate code changes"));
    stage.app.press("Enter");
    stage.app.press("Enter");
    let offer = pasted(&mut stage);
    assert!(text_of(&offer).ends_with("stops working.") && offer.bytes("text/html").is_some());
    assert_eq!(stage.open(), 3, "it waits for the answer");
    answer(&mut stage, Pasted::Pressed);
    assert_eq!(stage.open(), 2);
}

#[test]
fn ctrl_enter_pastes_the_plain_text() {
    let mut stage = opened();
    stage.app.press("Down");
    stage.app.press("Ctrl+Enter");
    let offer = pasted(&mut stage);
    assert!(offer.bytes("text/html").is_none() && text_of(&offer).starts_with("The gate"));
}

#[test]
fn a_press_on_a_row_pastes_it() {
    let mut stage = opened();
    stage.app.click(Role::ListItem, "192.168.1.40, from Web, 2 hours ago");
    assert_eq!(text_of(&pasted(&mut stage)), "192.168.1.40");
}

#[test]
fn a_refused_paste_leaves_the_panel_and_can_be_asked_for_again() {
    let mut stage = opened();
    stage.app.press("Enter");
    pasted(&mut stage);
    answer(&mut stage, Pasted::Refused);
    assert_eq!(stage.open(), 3);
    stage.app.press("Enter");
    pasted(&mut stage);
}

#[test]
fn what_an_administrators_window_is_not_given_is_said() {
    let mut stage = opened();
    stage.app.press("Enter");
    pasted(&mut stage);
    answer(&mut stage, Pasted::Elevated);
    assert_eq!(stage.open(), 3, "the panel made room for the notice");
    stage.app.window(2);
    stage.app.find_containing(Role::Label, "Press Ctrl+V to paste it there.");
}

#[test]
fn typing_finds_the_copies_with_those_words_or_from_that_app() {
    let mut stage = opened();
    stage.app.type_text("GATE");
    assert_eq!(rows(&mut stage), ["The"]);
    stage.app.press("Ctrl+A");
    stage.app.type_text("photos");
    assert_eq!(rows(&mut stage), ["Picture"]);
    stage.app.type_text("x");
    assert_eq!(rows(&mut stage), [""; 0]);
    stage.app.expect(Role::Label, "No copy has these words.");
}

#[test]
fn a_search_can_begin_with_p() {
    let mut stage = opened();
    stage.app.type_text("photos");
    assert_eq!(stage.app.find(Role::SearchField, SEARCH).value(), "photos");
    assert_eq!(rows(&mut stage), ["Picture"]);
    stage.app.press("Ctrl+A");
    stage.app.press("Delete");
    assert_eq!(rows(&mut stage).len(), 4);
    let names = stage.app.find(Role::Window, "org.dukovo.desktop").items();
    assert!(names.iter().all(|name| !name.ends_with("pinned")), "{names:?}");
}

#[test]
fn ctrl_p_pins_the_chosen_copy_whatever_is_typed_and_unpins_it_again() {
    let mut stage = opened();
    let pinned = "service restart sshd, from Terminal, 2 minutes ago, pinned";
    stage.app.type_text("sshd");
    stage.app.press("Ctrl+P");
    assert_eq!(stage.said(), "Pinned");
    stage.app.find(Role::ListItem, pinned);
    stage.app.press("Ctrl+P");
    assert_eq!(stage.said(), "Unpinned");
    stage.app.expect_none(Role::ListItem, pinned);
}

#[test]
fn p_pins_and_delete_removes_once_an_arrow_chose_a_copy() {
    let mut stage = opened();
    stage.app.press("Down");
    stage.app.press("Up");
    stage.app.type_text("p");
    assert_eq!(stage.said(), "Pinned");
    assert_eq!(stage.app.find(Role::SearchField, SEARCH).value(), "");
    let pinned = "service restart sshd, from Terminal, 2 minutes ago, pinned";
    stage.app.find(Role::ListItem, pinned);
    stage.app.press("Down");
    stage.app.press("Delete");
    assert_eq!(rows(&mut stage), ["service", "Picture", "192.168.1.40"]);
    // The next one is chosen then.
    stage.app.press("Delete");
    assert_eq!(rows(&mut stage), ["service", "192.168.1.40"]);
    // In a text, both are the field's.
    stage.app.type_text("sp");
    stage.app.press("Home");
    stage.app.press("Delete");
    assert_eq!(stage.app.find(Role::SearchField, SEARCH).value(), "p");
}

#[test]
fn enter_on_clear_all_clears_and_pastes_nothing() {
    let mut stage = opened();
    stage.app.press("Tab");
    assert!(stage.app.find(Role::Button, "Clear all").has_focus());
    stage.app.press("Enter");
    assert_eq!(rows(&mut stage), [""; 0]);
    assert!(!stage.asked().iter().any(|asked| matches!(asked, ShellRequest::Paste(_))));
    assert_eq!(stage.open(), 3);
}

#[test]
fn the_reader_says_which_copy_enter_would_paste() {
    let mut stage = opened_heard();
    let latest = "service restart sshd, from Terminal, 2 minutes ago";
    assert_eq!(stage.said(), latest);
    stage.app.type_text("gate");
    assert!(stage.said().starts_with("The gate code changes"));
    stage.app.type_text("x");
    assert_eq!(stage.said(), "No copy has these words.");
    stage.app.press("Ctrl+A");
    stage.app.press("Delete");
    assert_eq!(stage.said(), latest);
    stage.app.press("Delete");
    let heard = stage.heard();
    let [.., removed, next] = &heard[..] else { panic!("{heard:?}") };
    assert!(removed == "Removed" && next.starts_with("The gate"), "{heard:?}");
}

#[test]
fn a_paste_with_no_window_to_paste_into_says_that_the_copy_is_made() {
    let mut stage = opened();
    stage.app.press("Enter");
    pasted(&mut stage);
    answer(&mut stage, Pasted::NoWindow);
    assert_eq!(stage.open(), 3, "the panel made room for the notice");
    stage.app.window(2);
    stage.app.expect(Role::Label, "The copy is made. Press Ctrl+V where you want it.");
}

#[test]
fn clear_all_leaves_what_is_pinned() {
    let mut stage = filled_with_pin();
    stage.app.expect(Role::Label, "Something was left out: it is secret");
    stage.app.click(Role::Button, "Clear all");
    assert_eq!(rows(&mut stage), ["192.168.1.40"]);
    stage.app.expect_none(Role::Label, "Something was left out: it is secret");
}

#[test]
fn the_last_copy_is_offered_again_when_its_program_ends() {
    let mut stage = Stage::with("{}");
    stage.asked();
    words(&mut stage, 5, "notes", "kept");
    stage.app.advance(minutes(1));
    told(&mut stage, CopyState::ProgramEnded, 5, "", 0);
    let asked = stage.asked();
    let [ShellRequest::OfferCopy { offer, instead: Some(5) }] = &asked[..] else {
        panic!("{asked:?}")
    };
    assert_eq!(text_of(offer), "kept");
}

#[test]
fn a_secret_copied_after_it_drops_the_last_copy() {
    let mut stage = Stage::with(ON);
    stage.asked();
    words(&mut stage, 5, "notes", "kept");
    told(&mut stage, CopyState::Hidden, 0, "", 0);
    told(&mut stage, CopyState::ProgramEnded, 5, "", 0);
    told(&mut stage, CopyState::Cleared, 0, "", 0);
    assert!(stage.asked().is_empty());
}

#[test]
fn copy_makes_it_the_last_copy_and_removing_that_takes_it_off_the_clipboard() {
    let mut stage = opened();
    stage.app.press("Down");
    stage.app.press("Shift+F10");
    stage.app.click(Role::MenuItem, "Copy");
    assert_eq!(stage.open(), 2);
    let asked = stage.asked();
    let [ShellRequest::OfferCopy { offer, instead: None }] = &asked[..] else {
        panic!("{asked:?}")
    };
    assert!(text_of(offer).starts_with("The gate"));
    open(&mut stage);
    stage.app.press("Down");
    stage.app.press("Delete");
    assert!(matches!(stage.asked()[..], [ShellRequest::DropCopy]));
}

#[test]
fn the_panel_lies_by_the_text_cursor_or_in_the_middle() {
    let caret = |x, y| Some(ShellCaret { at: (x, y), size: (1, 20) });
    let place = |caret| {
        let mut stage = filled();
        stage.app.tell_shell(ShellEvent::Caret(caret));
        open(&mut stage);
        let (place, _) = stage.app.panel();
        (place.edges, place.margin)
    };
    assert_eq!(place(None), (0, [0; 4]));
    assert_eq!(place(caret(100, 200)), (edge::LEFT | edge::TOP, [226, 0, 0, 100]));
    // At the end of a line, and at the foot of the screen, over the line.
    assert_eq!(place(caret(1270, 200)).1, [226, 0, 0, 900]);
    let (edges, margin) = place(caret(100, 700));
    assert_eq!((edges, margin[3]), (edge::LEFT | edge::BOTTOM, 100));
    // A cursor that is on no screen says nothing.
    assert_eq!(place(caret(-50, 5000)), (0, [0; 4]));
}

#[test]
fn escape_closes_the_panel_with_nothing_pasted() {
    let mut stage = opened();
    stage.app.press("Escape");
    assert_eq!(stage.open(), 2);
    assert!(stage.asked().is_empty());
}

#[test]
fn ctrl_enter_on_a_copy_without_text_does_nothing() {
    let mut stage = opened();
    stage.app.press("Down");
    stage.app.press("Down");
    stage.app.press("Ctrl+Enter");
    stage.app.settle();
    assert!(!stage.asked().iter().any(|asked| matches!(asked, ShellRequest::Paste(_))));
    stage.app.press("Enter");
    assert!(pasted(&mut stage).bytes("image/png").is_some());
}

#[test]
fn no_app_that_captures_the_screen_is_given_what_was_copied_before() {
    let mut stage = opened();
    assert!(stage.app.panel_is_unshared());
}
