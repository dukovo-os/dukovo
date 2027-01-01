// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is asked of a key and read from it: recorded answers from Yubico's
//! python-fido2 (`tests/test_ctap2.py`), and a small key in software that
//! checks PINs and proofs with its own arithmetic.

use super::*;

mod fake;

use fake::{Fake, RP};

const HASH: [u8; 32] = [9; 32];

fn hex(text: &str) -> Vec<u8> {
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap()).collect()
}

fn open(fake: &mut Fake) -> Key<&mut Fake> {
    Key::open(fake).unwrap()
}

fn make<'a>(exclude: &'a [Vec<u8>]) -> Make<'a> {
    Make { rp: RP, client_hash: &HASH, user_id: b"1000", user_name: "sam", exclude, uv: false }
}

fn ask<'a>(allow: &'a [Vec<u8>]) -> Ask<'a> {
    Ask { rp: RP, client_hash: &HASH, allow, salt: None, uv: false }
}

#[test]
fn a_recorded_get_info_is_read() {
    let recorded =
        hex("a60182665532465f5632684649444f5f325f3002826375766d6b686d61632d736563726574035\
         0f8a011f38c0a4d15800617111f9edc7d04a462726bf5627570f564706c6174f469636c69656e7\
         450696ef4051904b0068101");
    let info = Info::parse(&recorded).unwrap();
    assert_eq!(info.versions, ["U2F_V2", "FIDO_2_0"]);
    assert_eq!(info.extensions, ["uvm", "hmac-secret"]);
    assert_eq!(info.aaguid[..], hex("f8a011f38c0a4d15800617111f9edc7d"));
    assert_eq!((info.rk, info.up, info.uv), (true, true, None));
    assert_eq!(info.client_pin, Some(false));
    assert_eq!((info.max_message, info.max_list, info.min_pin), (1200, 1, 4));
    assert_eq!(info.protocols, [1]);
    assert!(matches!(Info::parse(&recorded[..recorded.len() - 1]), Err(Error::Answer)));
}

#[test]
fn recorded_authenticator_data_is_read_and_nothing_cut_short() {
    let made = hex("0021f5fc0b85cd22e60623bcd7d1ca48948909249b4776eb515154e57b66ae12410000001cf8a\
         011f38c0a4d15800617111f9edc7d0040fe3aac036d14c1e1c65518b698dd1da8f596bc33e110\
         72813466c6bf3845691509b80fb76d59309b8d39e0a93452688f6ca3a39a76f3fc52744fb7394\
         8b15783a5010203262001215820643566c206dd00227005fa5de69320616ca268043a38f08bde\
         2e9dc45a5cafaf225820171353b2932434703726aae579fa6542432861fe591e481ea22d63997\
         e1a5290");
    let data = AuthData::parse(&made).unwrap();
    assert_eq!((data.flags, data.counter), (0x41, 28));
    let (credential, key) = data.attested.unwrap();
    assert_eq!(credential.len(), 64);
    assert!(matches!(key, Item::Map(pairs) if pairs.len() == 5));
    for end in 0..made.len() {
        assert!(AuthData::parse(&made[..end]).is_none(), "cut at {end}");
    }
    assert!(AuthData::parse(&[&made[..], &[0]].concat()).is_none());

    let proven = hex("0021f5fc0b85cd22e60623bcd7d1ca48948909249b4776eb515154e57b66ae12010000001d");
    let data = AuthData::parse(&proven).unwrap();
    assert_eq!((data.flags, data.counter, data.attested), (0x01, 29, None));
}

#[test]
fn a_credential_is_made_and_proven_with_a_pin_in_both_protocols() {
    for protocols in [&[1][..], &[2, 1]] {
        for tokens in [false, true] {
            let mut fake = Fake::new(protocols);
            fake.tokens = tokens;
            let mut key = open(&mut fake);
            key.set_pin("1234").unwrap();
            assert_eq!(key.info().client_pin, Some(true));

            let mut told = Vec::new();
            let made = key.make(&make(&[]), Some("1234"), &mut |w| told.push(w)).unwrap();
            assert_eq!(told, [Waiting::Touch]);
            assert!(made.hmac_secret);
            let allow = [made.credential.clone()];
            let proven = key.assert(&ask(&allow), Some("1234"), &mut |_| {}).unwrap();
            assert_eq!(proven.credential, made.credential);
            assert_eq!(proven.signature, b"signed");
            assert!(proven.secret.is_none());

            let salt = [5; 32];
            let salted = Ask { salt: Some(&salt), ..ask(&allow) };
            let first = key.assert(&salted, Some("1234"), &mut |_| {}).unwrap();
            let secret = first.secret.unwrap();
            assert_eq!(*secret, fake::derived(&made.credential, &salt));
            let shown = format!("{:?}", key.assert(&salted, Some("1234"), &mut |_| {}).unwrap());
            assert!(!shown.contains("secret"), "{shown}");
        }
    }
}

#[test]
fn a_wrong_pin_says_what_is_left_and_then_blocks() {
    let mut fake = Fake::new(&[2]);
    fake.pin = Some("1234".to_owned());
    fake.tries = 5;
    let mut key = open(&mut fake);
    let wrong =
        |key: &mut Key<&mut Fake>| key.make(&make(&[]), Some("9999"), &mut |_| {}).unwrap_err();
    // A PIN that no key has costs no try.
    assert!(matches!(key.make(&make(&[]), Some("99"), &mut |_| {}), Err(Error::PinLength)));
    assert!(matches!(wrong(&mut key), Error::WrongPin(Some(4))));
    assert!(matches!(wrong(&mut key), Error::WrongPin(Some(3))));
    // Three in a row: nothing until the key is plugged in again.
    assert!(matches!(wrong(&mut key), Error::PinReplug));
    assert_eq!(key.pin_tries().unwrap(), 2);
    fake.in_a_row = 0;
    let mut key = open(&mut fake);
    assert!(matches!(key.change_pin("9999", "4321"), Err(Error::WrongPin(Some(1)))));
    assert!(matches!(wrong(&mut key), Error::PinBlocked));
    assert!(matches!(wrong(&mut key), Error::PinBlocked));
}

#[test]
fn a_pin_is_set_once_and_changed_with_the_old_one() {
    let mut fake = Fake::new(&[2]);
    fake.min_pin = 6;
    let mut key = open(&mut fake);
    assert!(matches!(key.make(&make(&[]), Some("123456"), &mut |_| {}), Err(Error::PinNotSet)));
    assert!(matches!(key.change_pin("123456", "654321"), Err(Error::PinNotSet)));
    assert!(matches!(key.set_pin("12345"), Err(Error::PinShort(6))));
    key.set_pin("123456").unwrap();
    assert!(matches!(key.set_pin("123456"), Err(Error::PinAlreadySet)));
    key.change_pin("123456", "abcdef").unwrap();
    assert_eq!(fake.pin.as_deref(), Some("abcdef"));

    fake.force_change = true;
    let mut key = open(&mut fake);
    let refused = key.make(&make(&[]), Some("abcdef"), &mut |_| {});
    assert!(matches!(refused, Err(Error::PinChangeNeeded)));
}

#[test]
fn nothing_is_made_or_proven_without_a_pin_or_a_finger() {
    let mut fake = Fake::new(&[2]);
    let mut key = open(&mut fake);
    let allow = [vec![1; 32]];
    assert!(matches!(key.make(&make(&[]), None, &mut |_| {}), Err(Error::PinNeeded)));
    assert!(matches!(key.assert(&ask(&allow), None, &mut |_| {}), Err(Error::PinNeeded)));
    // Asking for the reader of a key that has none changes nothing.
    let by_finger = Make { uv: true, ..make(&[]) };
    assert!(matches!(key.make(&by_finger, None, &mut |_| {}), Err(Error::PinNeeded)));
}

#[test]
fn a_fingerprint_reader_stands_for_the_pin() {
    for tokens in [false, true] {
        let mut fake = Fake::new(&[2]);
        fake.reader = true;
        fake.tokens = tokens;
        let mut key = open(&mut fake);
        let made = key.make(&Make { uv: true, ..make(&[]) }, None, &mut |_| {}).unwrap();
        let allow = [made.credential];
        let salt = [1; 32];
        let asked = Ask { uv: true, salt: Some(&salt), ..ask(&allow) };
        let proven = key.assert(&asked, None, &mut |_| {}).unwrap();
        assert_eq!(*proven.secret.unwrap(), fake::derived(&allow[0], &salt));
    }
}

/// Twelve credentials of which the key, which takes three in a list, holds
/// the eighth.
fn many(fake: &mut Fake) -> Vec<Vec<u8>> {
    fake.pin = Some("1234".to_owned());
    fake.max_list = 3;
    let ids: Vec<_> = (1..=12).map(|n| vec![n; 32]).collect();
    fake.credentials.push(ids[7].clone());
    ids
}

#[test]
fn a_long_list_is_asked_in_parts_without_a_touch() {
    let mut fake = Fake::new(&[2]);
    let ids = many(&mut fake);
    let mut key = open(&mut fake);
    assert_eq!(key.knows(RP, &ids).unwrap(), Some(7));
    assert_eq!(key.knows(RP, &ids[..7]).unwrap(), None);
    assert_eq!(key.knows(RP, &[]).unwrap(), None);
    assert_eq!(fake.touches, 0);

    let mut key = open(&mut fake);
    let proven = key.assert(&ask(&ids), Some("1234"), &mut |_| {}).unwrap();
    assert_eq!(proven.credential, ids[7]);
    let refused = key.make(&make(&ids), Some("1234"), &mut |_| {});
    assert!(matches!(refused, Err(Error::AlreadyRegistered)));
    key.make(&make(&ids[..7]), Some("1234"), &mut |_| {}).unwrap();
    let none = key.assert(&ask(&ids[..7]), Some("1234"), &mut |_| {});
    assert!(matches!(none, Err(Error::NoCredential)));
}

#[test]
fn an_empty_list_or_one_too_long_for_the_key_asks_it_nothing() {
    let mut fake = Fake::new(&[2]);
    fake.pin = Some("1234".to_owned());
    let mut key = open(&mut fake);
    for allow in [&[][..], &[vec![1; 2000]], &[Vec::new()]] {
        let refused = key.assert(&ask(allow), Some("1234"), &mut |_| {});
        assert!(matches!(refused, Err(Error::NoCredential)), "{allow:?}");
    }
    assert_eq!(fake.asked, [GET_INFO]);
}

#[test]
fn an_answer_that_does_not_fit_what_was_asked_is_refused() {
    let mut fake = Fake::new(&[2]);
    fake.pin = Some("1234".to_owned());
    fake.credentials.push(vec![1; 32]);
    let allow = [vec![1; 32]];
    for lie in [fake::Lie::OtherRp, fake::Lie::NotVerified, fake::Lie::OtherCredential] {
        fake.lie = Some(lie);
        let mut key = open(&mut fake);
        let refused = key.assert(&ask(&allow), Some("1234"), &mut |_| {});
        assert!(matches!(refused, Err(Error::Answer)), "{lie:?}");
    }
}

#[test]
fn every_status_a_person_can_act_on_says_what_to_do() {
    for status in [0x19, 0x27, 0x2e, 0x2f, 0x31, 0x32, 0x34, 0x35, 0x36, 0x3a, 0x77] {
        let words = Error::status(status).to_string();
        assert!(words.ends_with('.') || words.ends_with("security-key pin"), "{words}");
        assert!(!words.contains('!'), "{words}");
    }
    assert!(Error::status(0x77).to_string().contains("0x77"));
}
