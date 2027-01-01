// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::path::Path;

use root_encryption::tokens;

use super::*;
use crate::screen::{letters, pixels, theme};

fn question(what: What, wrong: Option<&str>, other: bool) -> Question {
    Question { what, why: None, wrong: wrong.map(str::to_owned), other }
}

fn asked(question: Question) -> Asking {
    let mut asking = Asking::new();
    asking.told(Tell::Ask(question));
    asking
}

fn type_in(asking: &mut Asking, text: &str) {
    for c in text.chars() {
        assert!(matches!(asking.press(Press::Char(c)), Done::Nothing));
    }
}

fn prompt_of(asking: &Asking) -> Prompt {
    match asking.view("German").page {
        Page::Prompt(prompt) => prompt,
        page => panic!("{page:?}"),
    }
}

#[test]
fn each_question_has_its_words_field_and_buttons() {
    let passphrase = prompt_of(&asked(question(What::Passphrase, None, false)));
    assert_eq!(passphrase.heading, "Unlock this computer");
    assert_eq!(passphrase.words, "Type the passphrase of its disk, or the recovery key.");
    let field = |field| Some(FieldView { field, text: FieldText::Hidden(0) });
    assert_eq!(passphrase.password, field(Field::Passphrase));
    assert_eq!(passphrase.choices, [Button::Show]);
    assert_eq!((passphrase.lines, passphrase.keyboard), (Vec::new(), Some("German".into())));

    let pin = prompt_of(&asked(question(What::Pin, Some("That PIN is not right."), true)));
    assert_eq!(pin.words, "Type the PIN of its disk.");
    assert_eq!(pin.password, field(Field::Pin));
    assert_eq!(pin.choices, [Button::Show, Button::UsePassphrase]);
    assert_eq!(pin.lines[0].mark, Mark::Wrong);

    let mut why = question(What::Passphrase, None, true);
    why.why = Some("The TPM was cleared.".into());
    let mut why = asked(why);
    why.press(Press::CapsLock(true));
    let why = prompt_of(&why);
    assert_eq!(why.words, "The TPM was cleared.");
    assert_eq!(why.choices, [Button::Show, Button::UseSecurityKey]);
    assert_eq!(why.lines[0].mark, Mark::Warning);

    let pin = prompt_of(&asked(question(What::KeyPin, None, true)));
    assert_eq!(pin.words, "Type the PIN of your security key.");
    assert_eq!(pin.password, field(Field::KeyPin));
    assert_eq!(pin.choices, [Button::Show, Button::UsePassphrase]);

    // Nothing is typed while the key blinks, and the button has the focus.
    let mut touch = asked(question(What::Touch, None, true));
    touch.press(Press::CapsLock(true));
    type_in(&mut touch, "4711");
    let prompt = prompt_of(&touch);
    assert_eq!(prompt.words, "Touch your security key when it blinks.");
    assert_eq!((prompt.password, prompt.lines), (None, Vec::new()));
    assert!(prompt.keyboard.is_some(), "the secure key does nothing at the start");
    assert_eq!(prompt.choices, [Button::UsePassphrase]);
    let sent = touch.press(Press::Enter);
    assert!(matches!(sent, Done::Send(Reply::Other(What::Touch))), "{sent:?}");
}

/// The rest of a passphrase must not go into the field of a PIN.
#[test]
fn a_key_that_is_found_late_leaves_what_is_typed_to_be_sent_or_given_up() {
    let late = || {
        let mut asking = asked(question(What::Passphrase, None, false));
        type_in(&mut asking, "abc");
        assert_eq!(asking.told(Tell::Ask(question(What::KeyPin, Some("One."), true))), None);
        type_in(&mut asking, "de");
        let prompt = prompt_of(&asking);
        let field = FieldView { field: Field::Passphrase, text: FieldText::Hidden(5) };
        assert_eq!(prompt.password, Some(field));
        assert_eq!(prompt.choices, [Button::Show, Button::UseSecurityKey]);
        assert_eq!(prompt.lines[0].words, "Your security key is plugged in.");
        asking
    };
    let mut asking = late();
    let Done::Send(Reply::Secret(What::Passphrase, typed)) = asking.press(Press::Enter) else {
        panic!()
    };
    assert_eq!(*typed, "abcde");

    let mut asking = late();
    asking.press(Press::BackTab);
    asking.press(Press::BackTab);
    let said = asking.press(Press::Enter);
    assert!(matches!(said, Done::Say(Saying::Wrong(What::KeyPin))), "{said:?}");
    let prompt = prompt_of(&asking);
    assert_eq!(prompt.password.unwrap().text, FieldText::Hidden(0));
    assert_eq!(prompt.lines[0].words, "One.");

    // It was unplugged again: nothing is left of it.
    let mut asking = late();
    assert_eq!(asking.told(Tell::Ask(question(What::Passphrase, None, false))), None);
    let prompt = prompt_of(&asking);
    assert_eq!(prompt.password.unwrap().text, FieldText::Hidden(5));
    assert!(prompt.lines.is_empty() && prompt.choices == [Button::Show]);

    // With nothing typed the question is another at once.
    let mut asking = asked(question(What::Passphrase, None, false));
    let said = asking.told(Tell::Ask(question(What::KeyPin, None, true)));
    assert_eq!(said, Some(Saying::Asked(What::KeyPin)));
}

#[test]
fn a_keyboard_is_asked_for_while_there_is_none() {
    let mut asking = asked(question(What::Passphrase, None, false));
    assert!(!asking.keyboard_missing(false));
    assert!(asking.keyboard_missing(true));
    assert_eq!(prompt_of(&asking).lines[0].words, "Connect a keyboard to this computer");
    assert!(asking.keyboard_missing(false));
    assert!(prompt_of(&asking).lines.is_empty());
}

#[test]
fn what_is_typed_shows_only_as_a_count_until_show_is_chosen() {
    let mut asking = asked(question(What::Passphrase, None, false));
    type_in(&mut asking, "QXZ J\u{e9}");
    assert!(!format!("{:?}", asking.view("us")).contains("QXZ"));
    assert_eq!(prompt_of(&asking).password.unwrap().text, FieldText::Hidden(6));
    // Field, arrow, Show.
    asking.press(Press::Tab);
    asking.press(Press::Tab);
    asking.press(Press::Enter);
    assert_eq!(prompt_of(&asking).password.unwrap().text, FieldText::Shown("QXZ J\u{e9}".into()));
    assert_eq!(asking.view("us").focus, Some(Control::Button(Button::Hide)));
    asking.press(Press::Char(' '));
    assert_eq!(prompt_of(&asking).password.unwrap().text, FieldText::Hidden(6));
    type_in(&mut asking, &"a".repeat(40));
    asking.press(Press::Tab);
    asking.press(Press::Tab);
    asking.press(Press::Enter);
    let FieldText::Shown(end) = prompt_of(&asking).password.unwrap().text else { panic!() };
    assert_eq!(end, format!("\u{2026}{}", "a".repeat(SHOWN)));
}

#[test]
fn enter_sends_the_answer_and_nothing_is_taken_while_it_is_tried() {
    let mut asking = asked(question(What::Pin, None, true));
    assert!(matches!(asking.press(Press::Enter), Done::Nothing));
    type_in(&mut asking, "12345");
    asking.press(Press::Backspace);
    let Done::Send(Reply::Secret(What::Pin, pin)) = asking.press(Press::Enter) else { panic!() };
    assert_eq!(*pin, "1234");
    assert!(prompt_of(&asking).checking);
    asking.told(Tell::Trying);
    type_in(&mut asking, "99");
    assert_eq!(prompt_of(&asking).password.unwrap().text, FieldText::Hidden(0));
    assert!(matches!(asking.press(Press::PowerOff), Done::Send(Reply::PowerOff)));
}

#[test]
fn the_buttons_of_the_other_secret_and_the_layout() {
    let mut asking = asked(question(What::Pin, None, true));
    // Field, arrow, Show, Use the passphrase, the layout.
    for _ in 0..3 {
        asking.press(Press::Tab);
    }
    assert!(matches!(asking.press(Press::Enter), Done::Send(Reply::Other(What::Pin))));
    asking.press(Press::Tab);
    assert!(matches!(asking.press(Press::Enter), Done::SwitchLayout));
    asking.press(Press::BackTab);
    assert_eq!(asking.view("us").focus, Some(Control::Button(Button::UsePassphrase)));
}

#[test]
fn what_is_typed_stays_for_the_same_question_and_is_said_once() {
    let mut asking = Asking::new();
    let first = question(What::Passphrase, None, false);
    assert_eq!(asking.told(Tell::Ask(first.clone())), Some(Saying::Asked(What::Passphrase)));
    type_in(&mut asking, "abc");
    assert_eq!(asking.told(Tell::Ask(first)), None);
    assert_eq!(prompt_of(&asking).password.unwrap().text, FieldText::Hidden(3));
    asking.told(Tell::Trying);
    let wrong = question(What::Passphrase, Some("No."), false);
    assert_eq!(asking.told(Tell::Ask(wrong)), Some(Saying::Wrong(What::Passphrase)));
    assert_eq!(prompt_of(&asking).password.unwrap().text, FieldText::Hidden(0));
    assert_eq!(asking.told(Tell::Open(None)), Some(Saying::Open));
}

/// Draws the screen's pictures into `$UNLOCK_SHOTS`, with the fonts beneath
/// `$UNLOCK_FONTS`.
#[test]
#[ignore = "writes pictures for a person to look at"]
fn pictures_of_the_screen() {
    let folder = std::env::var("UNLOCK_SHOTS").expect("UNLOCK_SHOTS");
    let fonts = std::env::var("UNLOCK_FONTS").expect("UNLOCK_FONTS");
    let letters = letters(Path::new(&fonts));
    let theme = theme(&tokens::Root::default());
    let mut typing = asked(question(What::Passphrase, None, false));
    type_in(&mut typing, "correct horse");
    let wrong = asked(question(What::Passphrase, Some("That passphrase is not right."), false));
    let mut pin = asked(question(What::Pin, None, true));
    type_in(&mut pin, "4711");
    let mut late = asked(question(What::Passphrase, None, false));
    type_in(&mut late, "correct");
    late.told(Tell::Ask(question(What::KeyPin, None, true)));
    let key_pin = asked(question(What::KeyPin, Some("That PIN is wrong. 7 tries are left."), true));
    let touch = asked(question(What::Touch, None, true));
    let size = (1280, 800);
    for (name, asking) in [
        ("unlock-asked", &typing),
        ("unlock-wrong", &wrong),
        ("unlock-pin", &pin),
        ("unlock-key-late", &late),
        ("unlock-key-pin", &key_pin),
        ("unlock-key-touch", &touch),
    ] {
        let bytes = pixels(&asking.view("German"), &theme, &*letters, size, true);
        let file = std::fs::File::create(Path::new(&folder).join(format!("{name}.png"))).unwrap();
        let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), size.0, size.1);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let rgb: Vec<u8> =
            bytes.as_chunks::<4>().0.iter().flat_map(|p| [p[2], p[1], p[0]]).collect();
        encoder.write_header().unwrap().write_image_data(&rgb).unwrap();
    }
}
