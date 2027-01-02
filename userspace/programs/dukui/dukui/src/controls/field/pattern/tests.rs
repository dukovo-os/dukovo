// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The forms of text by themselves: how each shows, what it stops, what is
//! a whole value, and that no edit puts the shown text, the value and the
//! cursor out of step.

use super::*;
use crate::rng::Rng;

fn typed(pattern: &InputPattern, region: Option<&str>, text: &str) -> String {
    let shape = pattern.shape(region);
    shape.shaped(&shape.kept(text)).text
}

/// The digits that keyboards of other scripts type.
#[test]
fn a_digit_of_any_script_counts_and_reaches_the_command_in_ascii() {
    for port in ["٨٠٨٠", "۸۰۸۰", "८०८०", "৮০৮০", "８０８０"] {
        let shape = InputPattern::Port.shape(None);
        assert_eq!(shape.value(&shape.kept(port)), "8080", "{port}");
    }
    assert_eq!(typed(&InputPattern::IpAddress, None, "١٠.0.0.١"), "10.0.0.1");
}

#[test]
fn only_the_beginning_of_an_endless_text_is_read() {
    let text = format!("{}12", "x".repeat(MOST_READ));
    assert_eq!(typed(&InputPattern::Port, None, &text), "");
}

fn all() -> Vec<InputPattern> {
    vec![
        InputPattern::Phone,
        InputPattern::CardNumber,
        InputPattern::Iban,
        InputPattern::PostalCode,
        InputPattern::IpAddress,
        InputPattern::IpAddressPrefix,
        InputPattern::Port,
        InputPattern::HardwareAddress,
        InputPattern::code(&[4, 4]),
        InputPattern::custom("(AA) ###-**"),
    ]
}

#[test]
fn each_form_shows_its_separators_as_the_characters_come() {
    let phone = InputPattern::Phone;
    assert_eq!(typed(&phone, Some("US"), "5551234567"), "(555) 123-4567");
    assert_eq!(typed(&phone, Some("US"), "555"), "(555");
    assert_eq!(typed(&phone, Some("FR"), "0612345678"), "06 12 34 56 78");
    assert_eq!(typed(&phone, None, "5551234567890"), "555 123 4567 890");
    assert_eq!(typed(&phone, Some("US"), "+4930123456"), "+493 012 3456");
    assert_eq!(typed(&InputPattern::CardNumber, None, "4111111111111111"), "4111 1111 1111 1111");
    assert_eq!(typed(&InputPattern::CardNumber, None, "378282246310005"), "3782 822463 10005");
    assert_eq!(typed(&InputPattern::Iban, None, "de89370400440532013000"), {
        "DE89 3704 0044 0532 0130 00"
    });
    assert_eq!(typed(&InputPattern::PostalCode, Some("CA"), "k1a0b1"), "K1A 0B1");
    assert_eq!(typed(&InputPattern::PostalCode, Some("GB"), "sw1a1aa"), "SW1A 1AA");
    assert_eq!(typed(&InputPattern::IpAddressPrefix, None, "192.168.1.24/24"), {
        "192.168.1.24 / 24"
    });
    assert_eq!(typed(&InputPattern::HardwareAddress, None, "AA-BB-cc:01:02:03"), {
        "aa:bb:cc:01:02:03"
    });
    assert_eq!(typed(&InputPattern::code(&[4, 4]), None, "k7qm4x"), "K7QM   4X");
    assert_eq!(typed(&InputPattern::custom("### ### ####"), None, "5551234"), "555 123 4");
}

#[test]
fn what_cannot_fit_is_stopped() {
    assert_eq!(typed(&InputPattern::CardNumber, None, "41a1-1"), "4111");
    assert_eq!(typed(&InputPattern::IpAddress, None, "192.300..2x"), "192.30.2");
    assert_eq!(typed(&InputPattern::IpAddress, None, "fe80::1:::2"), "fe80::1:2");
    assert_eq!(typed(&InputPattern::Port, None, "700000"), "70000");
    assert_eq!(typed(&InputPattern::Iban, None, "1DE89"), "DE89");
}

#[test]
fn a_whole_value_is_checked_and_says_why_not() {
    let right = [
        (InputPattern::Phone, "+4930123456"),
        (InputPattern::CardNumber, "4111111111111111"),
        (InputPattern::Iban, "DE89370400440532013000"),
        (InputPattern::PostalCode, "K1A0B1"),
        (InputPattern::IpAddress, "fe80::1"),
        (InputPattern::IpAddressPrefix, "192.168.1.24/24"),
        (InputPattern::Port, "65535"),
        (InputPattern::HardwareAddress, "aa:bb:cc:01:02:03"),
        (InputPattern::code(&[4, 4]), "K7QM4XYZ"),
        (InputPattern::custom("## AA"), "12ab"),
    ];
    for (pattern, value) in right {
        assert_eq!(pattern.check(value), Ok(()), "{value}");
    }
    let wrong = [
        (InputPattern::Phone, "555"),
        (InputPattern::CardNumber, "4111111111111112"),
        (InputPattern::Iban, "DE88370400440532013000"),
        (InputPattern::PostalCode, "K1"),
        (InputPattern::IpAddress, "192.168.1"),
        (InputPattern::IpAddressPrefix, "192.168.1.24/33"),
        (InputPattern::Port, "70000"),
        (InputPattern::HardwareAddress, "aa:bb"),
        (InputPattern::code(&[4, 4]), "K7QM"),
        (InputPattern::custom("## AA"), "12"),
    ];
    for (pattern, value) in wrong {
        assert!(pattern.check(value).is_err(), "{value}");
    }
    assert_eq!(InputPattern::Port.check("70000"), Err(Text::message("dukui-pattern-port")));
}

#[test]
fn any_edit_leaves_the_shown_text_the_value_and_the_cursor_in_step() {
    let pieces = ["1", "2", "34", "9", "a", "F", "x", ".", ":", "/", " ", "-", "+", "é", ""];
    let mut rng = Rng::seeded(12);
    let mut below = |end: usize| (rng.next_u64() % end as u64) as usize;
    for pattern in all() {
        for region in [None, Some("US"), Some("GB"), Some("RU")] {
            let shape = pattern.shape(region);
            let mut characters = Vec::new();
            for _ in 0..600 {
                let shaped = shape.shaped(&characters);
                // The text is ASCII or the template's, so every byte is a
                // place.
                let start = below(shaped.text.len() + 1);
                let end = (start + below(3)).min(shaped.text.len());
                let inserted = pieces[below(pieces.len())];
                let cursor = if below(2) == 0 { start } else { end };
                let after = shape.edit(&mut characters, &shaped, start..end, inserted, cursor);
                let next = shape.shaped(&characters);
                assert!(shape.fits(&characters), "{pattern:?} holds {characters:?}");
                assert!(after <= characters.len(), "{pattern:?}: cursor past the characters");
                assert!(next.text.is_char_boundary(next.place(after)));
                // What shows, without its separators, is what was sent.
                assert_eq!(shape.kept(&next.text), characters, "{pattern:?}: {}", next.text);
                assert_eq!(shape.kept(&shape.value(&characters)), characters, "{pattern:?}");
            }
        }
    }
}
