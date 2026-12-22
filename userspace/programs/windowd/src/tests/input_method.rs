// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The input method windowd plays for a test (`dukovo_test_input_v1`,
//! version 3, ADR 1034): composed text, committed text and deleted text
//! reach the text input that the program of the window with the
//! keyboard enabled and no other, and the test is told what the
//! program committed of it.
//!
//! Run with `--features test-input`.

use std::time::{Duration, Instant};

use window_protocols::client::TextInputSaid;
use window_protocols::test_input::TEXT_MOST;
use window_test::{ContentHint, ContentPurpose, Heard, TextSent};

use super::test_input::{Tester, drive, send, start, with_window};
use super::{PATIENCE, Program, World};
use crate::text_input::SURROUNDING_MOST;

/// The text a field holds, and where its cursor is.
const FIELD: (&str, i32) = ("tea at four", 3);

impl World {
    /// Has `program` enable a text input for a field that is an email
    /// address with completion, which holds [`FIELD`].
    fn enables_text_input(&mut self, program: &Program) {
        self.ask(program, |client| {
            client.use_text_input().unwrap();
            let (surrounding, cursor) = FIELD;
            let (purpose, hints) = (ContentPurpose::Email, ContentHint::Completion);
            client.enable_text_input(purpose, hints, surrounding, cursor).unwrap();
        });
    }

    /// What `program` is next sent by an input method.
    fn text_sent(&mut self, program: &Program) -> TextSent {
        self.ask(program, |client| {
            let sent = |heard: &Heard| match heard {
                Heard::Text(sent) => Some(sent.clone()),
                _ => None,
            };
            client.wait(PATIENCE, sent).unwrap()
        })
    }
}

/// What the test is told of the window's text input once `found` likes
/// it.
fn said_when(
    world: &mut World,
    tester: &Tester,
    found: fn(&TextInputSaid) -> bool,
) -> TextInputSaid {
    drive(world, tester, move |driver| {
        let until = Instant::now() + PATIENCE;
        loop {
            driver.finish().unwrap();
            let said = driver.input().text_input();
            if found(&said) {
                return said;
            }
            assert!(Instant::now() < until, "the window server never said it; it said {said:?}");
            std::thread::sleep(Duration::from_millis(2));
        }
    })
}

/// A desktop with a window that enabled a text input, and a driver
/// that was told so.
fn with_text_input() -> (World, Program, Tester) {
    let (mut world, program, tester) = with_window();
    world.enables_text_input(&program);
    said_when(&mut world, &tester, |said| said.enabled);
    (world, program, tester)
}

#[test]
fn composed_text_reaches_the_text_input_as_a_preedit_with_the_serial_of_its_last_commit() {
    let (mut world, program, tester) = with_text_input();
    send(&mut world, &tester, |driver| driver.input().compose("é", 0, 2).unwrap()).unwrap();
    let commits = world.ask(&program, |client| client.text_input_commits());
    let expected =
        TextSent { serial: commits, preedit: Some(("é".into(), 0, 2)), ..TextSent::default() };
    assert_eq!(world.text_sent(&program), expected);
}

#[test]
fn a_composition_with_no_cursor_says_so() {
    let (mut world, program, tester) = with_text_input();
    send(&mut world, &tester, |driver| driver.input().compose("e", -1, -1).unwrap()).unwrap();
    let sent = world.text_sent(&program);
    assert_eq!(sent.preedit, Some(("e".into(), -1, -1)));
}

#[test]
fn committed_text_reaches_the_text_input() {
    let (mut world, program, tester) = with_text_input();
    send(&mut world, &tester, |driver| driver.input().commit("é").unwrap()).unwrap();
    let commits = world.ask(&program, |client| client.text_input_commits());
    let expected = TextSent { serial: commits, commit: Some("é".into()), ..TextSent::default() };
    assert_eq!(world.text_sent(&program), expected);
}

#[test]
fn text_around_the_cursor_is_deleted_by_bytes_before_and_after() {
    let (mut world, program, tester) = with_text_input();
    send(&mut world, &tester, |driver| driver.input().delete_around(2, 1).unwrap()).unwrap();
    let commits = world.ask(&program, |client| client.text_input_commits());
    let expected = TextSent { serial: commits, delete: Some((2, 1)), ..TextSent::default() };
    assert_eq!(world.text_sent(&program), expected);
}

#[test]
fn the_serial_is_that_of_the_last_commit_the_program_made() {
    let (mut world, program, tester) = with_text_input();
    world.ask(&program, |client| {
        client.commit_text_input().unwrap();
        client.commit_text_input().unwrap();
    });
    let commits = world.ask(&program, |client| client.text_input_commits());
    assert_eq!(commits, 3);
    send(&mut world, &tester, |driver| driver.input().commit("a").unwrap()).unwrap();
    assert_eq!(world.text_sent(&program).serial, 3);
}

#[test]
fn a_window_that_enabled_no_text_input_is_sent_nothing() {
    let (mut world, program, tester) = with_window();
    world.ask(&program, |client| client.use_text_input().unwrap());
    send(&mut world, &tester, |driver| {
        driver.input().compose("é", 0, 2).unwrap();
        driver.input().commit("é").unwrap();
        driver.input().delete_around(1, 1).unwrap();
    })
    .unwrap();
    assert_eq!(world.text_input_heard(&program), [Heard::TextInput(true)]);
    // Once it enables one, the next thing sent is the first it hears.
    world.enables_text_input(&program);
    send(&mut world, &tester, |driver| driver.input().commit("a").unwrap()).unwrap();
    assert_eq!(world.text_sent(&program).commit.as_deref(), Some("a"));
}

#[test]
fn a_window_without_the_keyboard_is_sent_nothing_though_its_program_enabled_a_text_input() {
    let mut world = World::one_screen();
    let behind = world.program();
    world.show(&behind, (320, 200), 7);
    world.enables_text_input(&behind);
    let front = world.program();
    world.show(&front, (320, 200), 8);
    let tester = start(&mut world);
    send(&mut world, &tester, |driver| driver.input().commit("a").unwrap()).unwrap();
    assert_eq!(world.text_input_heard(&behind), [Heard::TextInput(true), Heard::TextInput(false)]);
    // It is entered again with the keyboard, and enabled no more: the
    // text input begins disabled, and the program enables it for the
    // field the person is in.
    world.switch();
    send(&mut world, &tester, |driver| driver.input().commit("b").unwrap()).unwrap();
    assert_eq!(world.text_input_heard(&behind), [Heard::TextInput(true)]);
    world.ask(&behind, |client| {
        let (surrounding, cursor) = FIELD;
        let (purpose, hints) = (ContentPurpose::Normal, ContentHint::empty());
        client.enable_text_input(purpose, hints, surrounding, cursor).unwrap();
    });
    send(&mut world, &tester, |driver| driver.input().commit("c").unwrap()).unwrap();
    assert_eq!(world.text_sent(&behind).commit.as_deref(), Some("c"));
}

#[test]
fn a_text_input_enabled_while_its_program_has_no_keyboard_is_not_enabled() {
    let mut world = World::one_screen();
    let behind = world.program();
    world.show(&behind, (320, 200), 7);
    let front = world.program();
    world.show(&front, (320, 200), 8);
    let tester = start(&mut world);
    // The program asks for text while another window has the keyboard.
    world.enables_text_input(&behind);
    world.settle();
    assert_eq!(said_when(&mut world, &tester, |_| true), TextInputSaid::default());
    world.switch();
    send(&mut world, &tester, |driver| driver.input().commit("a").unwrap()).unwrap();
    assert_eq!(world.text_input_heard(&behind), [Heard::TextInput(true)]);
    assert_eq!(said_when(&mut world, &tester, |_| true), TextInputSaid::default());
}

#[test]
fn the_test_is_told_what_the_program_committed_of_its_text_input() {
    let (mut world, program, tester) = with_window();
    // Nothing is enabled when the test binds.
    assert_eq!(said_when(&mut world, &tester, |_| true), TextInputSaid::default());
    world.enables_text_input(&program);
    let said = said_when(&mut world, &tester, |said| said.enabled);
    let expected = TextInputSaid {
        enabled: true,
        purpose: u32::from(ContentPurpose::Email),
        hints: ContentHint::Completion.bits(),
        surrounding: FIELD.0.to_owned(),
        cursor: FIELD.1,
    };
    assert_eq!(said, expected);
    // The program disables it.
    world.ask(&program, |client| client.disable_text_input().unwrap());
    said_when(&mut world, &tester, |said| *said == TextInputSaid::default());
}

#[test]
fn a_test_that_binds_late_is_told_what_the_program_committed_before() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, (320, 200), 7);
    world.enables_text_input(&program);
    let tester = start(&mut world);
    let said = said_when(&mut world, &tester, |said| said.enabled);
    assert_eq!(said.surrounding, FIELD.0);
}

#[test]
fn the_test_is_told_a_text_input_is_not_enabled_once_the_keyboard_goes_to_another_window() {
    let (mut world, _program, tester) = with_text_input();
    let other = world.program();
    world.show(&other, (320, 200), 8);
    said_when(&mut world, &tester, |said| *said == TextInputSaid::default());
}

/// What the test is told of a field of `purpose` and `hints` that holds
/// `text`, with the cursor at byte `cursor`, once the window's program
/// enabled it.
fn said_of_field(
    purpose: ContentPurpose,
    hints: ContentHint,
    text: String,
    cursor: i32,
) -> TextInputSaid {
    let (mut world, program, tester) = with_window();
    world.ask(&program, move |client| {
        client.use_text_input().unwrap();
        client.enable_text_input(purpose, hints, &text, cursor).unwrap();
    });
    said_when(&mut world, &tester, |said| said.enabled)
}

#[test]
fn a_long_text_is_told_cut_around_the_cursor_with_the_cursor_s_place_in_what_is_told() {
    let text = format!("{}{}{}", "a".repeat(1000), "b".repeat(1000), "c".repeat(1000));
    let (purpose, hints) = (ContentPurpose::Normal, ContentHint::empty());
    let said = said_of_field(purpose, hints, text.clone(), 1500);
    assert_eq!(said.surrounding.len(), TEXT_MOST);
    let cursor = usize::try_from(said.cursor).unwrap();
    assert_eq!(cursor, TEXT_MOST / 2);
    assert_eq!(said.surrounding, text[1500 - cursor..1500 - cursor + TEXT_MOST]);
    // Near an end, as much is told as there is on that side.
    let said = said_of_field(purpose, hints, text.clone(), 2990);
    assert_eq!((said.surrounding.len(), said.cursor), (TEXT_MOST, 502));
    assert!(said.surrounding.ends_with("cccc"));
}

#[test]
fn the_test_is_told_nothing_of_the_text_of_a_hidden_or_sensitive_field() {
    for hints in [ContentHint::HiddenText, ContentHint::SensitiveData] {
        let said = said_of_field(ContentPurpose::Password, hints, "hunter2".to_owned(), 7);
        let expected = TextInputSaid {
            enabled: true,
            purpose: u32::from(ContentPurpose::Password),
            hints: hints.bits(),
            surrounding: String::new(),
            cursor: 0,
        };
        assert_eq!(said, expected);
    }
}

#[test]
fn a_text_around_the_cursor_longer_than_the_protocol_allows_is_dropped() {
    let (purpose, hints) = (ContentPurpose::Normal, ContentHint::empty());
    let said = said_of_field(purpose, hints, "a".repeat(SURROUNDING_MOST + 1), 3);
    assert_eq!((said.surrounding.as_str(), said.cursor), ("", 0));
    let said = said_of_field(purpose, hints, "a".repeat(SURROUNDING_MOST), 3);
    assert_eq!((said.surrounding.len(), said.cursor), (TEXT_MOST, 3));
}

#[test]
fn what_a_program_asks_while_another_window_has_the_keyboard_is_dropped_as_it_comes() {
    let (mut world, program, tester) = with_text_input();
    let other = world.program();
    world.show(&other, (320, 200), 8);
    said_when(&mut world, &tester, |said| *said == TextInputSaid::default());
    let heard = world.text_input_heard(&program);
    assert_eq!(heard, [Heard::TextInput(true), Heard::TextInput(false)]);
    // The program asks, from the back, for its text input to be enabled
    // for another field, and commits only once it has the keyboard back.
    world.ask(&program, |client| {
        let (purpose, hints) = (ContentPurpose::Url, ContentHint::empty());
        client.ask_text_input(purpose, hints, "from the back", 4).unwrap();
    });
    world.switch();
    assert_eq!(world.text_input_heard(&program), [Heard::TextInput(true)]);
    world.ask(&program, |client| client.commit_text_input().unwrap());
    world.settle();
    assert_eq!(said_when(&mut world, &tester, |_| true), TextInputSaid::default());
    send(&mut world, &tester, |driver| driver.input().commit("a").unwrap()).unwrap();
    assert_eq!(world.text_input_heard(&program), []);
}

#[test]
fn a_second_text_input_enabled_beside_the_first_is_not_and_text_goes_to_the_first_alone() {
    let (mut world, program, tester) = with_text_input();
    world.ask(&program, |client| client.enable_second_text_input("second").unwrap());
    world.settle();
    let said = said_when(&mut world, &tester, |_| true);
    assert_eq!(said.surrounding, FIELD.0);
    world.text_input_heard(&program);
    send(&mut world, &tester, |driver| driver.input().commit("a").unwrap()).unwrap();
    let commits = world.ask(&program, |client| client.text_input_commits());
    let expected = TextSent { serial: commits, commit: Some("a".into()), ..TextSent::default() };
    assert_eq!(world.text_input_heard(&program), [Heard::Text(expected)]);
}

#[test]
fn the_test_is_told_a_text_input_is_not_enabled_once_its_window_is_gone() {
    let (mut world, program, tester) = with_text_input();
    world.ask(&program, |client| client.close_window().unwrap());
    said_when(&mut world, &tester, |said| *said == TextInputSaid::default());
}

#[test]
fn a_private_window_s_field_is_told_as_none_from_its_commit() {
    let (mut world, program, tester) = with_text_input();
    said_when(&mut world, &tester, |said| said.enabled);
    world.ask(&program, |client| {
        let private = window_protocols::title_bar::bar::PRIVATE;
        let kind = window_protocols::title_bar::Kind::Normal;
        client.hint(|object| object.hints(private, kind)).unwrap();
    });
    said_when(&mut world, &tester, |said| *said == TextInputSaid::default());
    // The program still types in it: only the test is told nothing.
    world.ask(&program, |client| {
        let kind = ContentPurpose::Normal;
        client.enable_text_input(kind, ContentHint::empty(), "secret", 6).unwrap();
    });
    world.settle();
    said_when(&mut world, &tester, |said| *said == TextInputSaid::default());
}
