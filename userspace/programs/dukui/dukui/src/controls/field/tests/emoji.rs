// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Emoji and symbols in the words of controls: how they look among letters, in
//! a control that is dim, under a selection and where a line is cut, that the
//! keys take each for one letter, and what the reader and a password's dots
//! make of them.

use super::{Command, account, node, ran};
use crate::access::Role;
use crate::controls::golden::{sheets, sheets_after};
use crate::controls::tests::{Cmd, E};
use crate::layout::{Length, Point, Size};
use crate::widget::{PointerPhase, pointer};
use crate::window_tree::WindowTree;
use crate::{Element, IntoElement, Text, button, col, row, text, text_field};

const FAMILY: &str = "👨\u{200D}👩\u{200D}👧";

#[test]
fn emoji_and_symbols_among_words_in_their_variants() {
    let words = |words: &'static str| text(Text::verbatim(words));
    let view: E = col![
        words("Party 🎉 at 3 → 4, ♠ ■ ★").heading(),
        words(
            "With 👨\u{200D}👩\u{200D}👧, 👍\u{1F3FD}, 🇩🇪, 1\u{FE0F}\u{20E3} and \u{2764}\u{FE0F}"
        ),
        words("Small: 😀 🚀 ♠\u{FE0F} ♠ →").caption(),
        words("let x = \"👋\"; // →").mono(),
        words("What nobody knows: \u{1FAE9} \u{E000}"),
        words("مرحبا 🎉 مرحبا"),
        words("A photo 😍 of us 👨\u{200D}👩\u{200D}👧🇯🇵 there")
            .single_line()
            .width(Length::Fixed(150.0)),
        row![
            button(Cmd::Save).content(words("Like 👍")),
            button(Cmd::Locked(true)).content(words("Like 👍")),
        ]
        .spacing(8.0),
    ]
    .padding(8.0)
    .spacing(4.0);
    sheets("emoji", Size::new(250.0, 250.0), &view);
}

#[test]
fn an_emoji_under_a_selection_in_its_variants() {
    let view: Element<Command> =
        col![text_field("Ada 😀 and 🇩🇪", Command::SetName)].padding(8.0).into_element();
    let select = |window: &mut WindowTree| {
        let place = window.node(&[0]).expect("the field shows").place;
        let at = |x: f64| Point::new(x, place.center().y);
        window.event(&pointer(PointerPhase::Down, at(place.left() + 2.0)));
        window.event(&pointer(PointerPhase::Move, at(place.right() - 2.0)));
        window.event(&pointer(PointerPhase::Up, at(place.right() - 2.0)));
    };
    sheets_after("emoji-selected", Size::new(180.0, 60.0), &view, &select);
}

#[test]
fn the_keys_take_an_emoji_for_one_letter() {
    let mut app = account();
    let name = |app: &mut crate::testing::TestApp| app.find(Role::TextField, "Name").value();
    app.click(Role::TextField, "Name");
    app.commit(&format!("ab{FAMILY}🇩🇪👍\u{1F3FD}"));
    app.press("Left");
    app.press("Backspace");
    assert_eq!(name(&mut app), format!("ab{FAMILY}👍\u{1F3FD}"));
    app.press("Left");
    app.type_text("c");
    assert_eq!(name(&mut app), format!("abc{FAMILY}👍\u{1F3FD}"));
    app.press("Delete");
    app.press("Shift+End");
    app.press("Backspace");
    assert_eq!(name(&mut app), "abc");
}

#[test]
fn the_reader_gets_an_emoji_as_it_was_written_and_a_password_one_dot_for_it() {
    let mut app = account();
    app.click(Role::TextField, "Name");
    app.commit("Ada 🇩🇪 →");
    let read = node(&mut app, Role::TextField, "Name");
    assert_eq!((&*read.value, &read.lines[..]), ("Ada 🇩🇪 →", &["Ada 🇩🇪 →".to_owned()][..]));
    app.click(Role::PasswordField, "Password");
    app.commit(&format!("a{FAMILY}b"));
    assert_eq!(node(&mut app, Role::PasswordField, "Password").lines, ["•••"]);
    let Some(Command::SetPassword(secret)) = ran().pop() else { panic!("a password was sent") };
    assert_eq!(secret.expose_secret(), format!("a{FAMILY}b"));
}
