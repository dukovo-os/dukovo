// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Smart cards: whom one is unlocked for and until when, and what it takes
//! with its PIN each time.

use keysd::protocol::{CardState, Done, KeyId, Line, Request, Why};
use p256::ecdsa::signature::Verifier as _;
use p256::ecdsa::{Signature, VerifyingKey};
use p256::pkcs8::DecodePublicKey as _;
use radix_abi::process::LoginKind;

use virtual_key::Options;

use super::world::{ALICE, BOB, Fake, World, secret};

fn prove(key: KeyId, pin: &str) -> Request {
    Request::Prove { key, message: b"a challenge".to_vec(), pin: secret(pin) }
}

#[test]
fn an_unlocked_card_works_for_its_person_alone_until_it_is_locked() {
    let world = World::new();
    world.card();
    world.sign_in_at_console(BOB);
    let (mut alice, mut bob) = (world.alice(), world.program(BOB, LoginKind::Console));
    let key = alice.card_keys()["9a"];
    assert_eq!(alice.sign(key, None).unwrap_err().why, Why::PinNeeded);
    alice.unlock("123456").unwrap();
    alice.sign(key, None).unwrap();
    // An agent is in no session, and signs for her too.
    world.program(ALICE, LoginKind::None).sign(key, None).unwrap();
    world.until_card_is(CardState::Mine);

    assert_eq!(bob.sign(key, None).unwrap_err().why, Why::PinNeeded);
    assert_eq!(world.root().sign(key, None).unwrap_err().why, Why::PinNeeded);
    // He cannot take it over, nor spend the tries of her PIN.
    assert_eq!(bob.unlock("123456").unwrap_err().why, Why::Busy);
    let change = |old: &str| Request::ChangePin {
        name: "card0".into(),
        old: secret(old),
        new: secret("654321"),
    };
    assert_eq!(bob.refused(&change("000000")), Why::Busy);
    bob.done(&Request::Lock);
    alice.sign(key, None).unwrap();

    alice.done(&change("123456"));
    alice.sign(key, None).unwrap();
    alice.done(&Request::Lock);
    world.until_card_is(CardState::Locked);
    assert_eq!(alice.sign(key, None).unwrap_err().why, Why::PinNeeded);
    bob.unlock("654321").unwrap();
    bob.sign(key, None).unwrap();
}

#[test]
fn a_card_is_locked_when_its_person_leaves_the_computer() {
    let world = World::new();
    let card = world.card();
    let mut alice = world.alice();
    let key = alice.card_keys()["9a"];
    alice.unlock("123456").unwrap();
    let before = card.power_cuts();
    world.at_screen(None);
    world.until_card_is(CardState::Locked);
    assert_eq!(card.power_cuts(), before + 1, "the card itself forgot the PIN");
    world.at_screen(Some(ALICE));
    assert_eq!(alice.sign(key, None).unwrap_err().why, Why::PinNeeded, "she comes back");

    // At a console it lasts as long as that session, whoever is at the screen.
    world.sign_in_at_console(ALICE);
    let mut at_console = world.program(ALICE, LoginKind::Console);
    at_console.unlock("123456").unwrap();
    world.at_screen(Some(BOB));
    at_console.sign(key, None).unwrap();
    drop(at_console);
    world.sign_out_of_console(ALICE);
    world.until_card_is(CardState::Locked);
    assert_eq!(card.power_cuts(), before + 2);
}

#[test]
fn a_proof_checks_the_pin_anew_and_leaves_the_card_as_it_was() {
    let world = World::new();
    let card = world.card();
    let (mut alice, mut root) = (world.alice(), world.root());
    let (key, public) = {
        let lines = alice.ask(&Request::CardKeys).0;
        let Line::Key { public, .. } = &lines[0] else { panic!("no key") };
        (alice.card_keys()["9a"], VerifyingKey::from_public_key_der(public).unwrap())
    };
    let mut proven = |pin: &str| match root.ask(&prove(key, pin)).1 {
        Ok(Done::Signed(signature)) => {
            let signature = Signature::from_der(&signature).unwrap();
            public.verify(b"a challenge", &signature).unwrap();
            Ok(())
        }
        Ok(_) => panic!("no signature"),
        Err(no) => Err(no.why),
    };
    let before = card.power_cuts();
    proven("123456").unwrap();
    assert_eq!(card.power_cuts(), before + 1, "it was locked, and is again");
    assert_eq!(alice.sign(key, None).unwrap_err().why, Why::PinNeeded);

    alice.unlock("123456").unwrap();
    proven("123456").unwrap();
    alice.sign(key, None).unwrap();
    assert_eq!(proven("000000"), Err(Why::PinWrong), "hers does not stand in for it");
    assert_eq!(alice.sign(key, None).unwrap_err().why, Why::PinNeeded);
    assert_eq!(root.refused(&prove([0; 32], "123456")), Why::Absent);
}

#[test]
fn a_key_for_signatures_has_the_pin_each_time() {
    let world = World::new();
    world.card();
    let mut alice = world.alice();
    let key = alice.card_keys()["9c"];
    assert_eq!(alice.sign(key, Some("123456")).unwrap_err().why, Why::PinNeeded, "locked");
    alice.unlock("123456").unwrap();
    // What unlocked the card is good for the first, as OpenSSH relies on.
    alice.sign(key, None).unwrap();
    assert_eq!(alice.sign(key, None).unwrap_err().why, Why::PinNeeded);
    for _ in 0..2 {
        alice.sign(key, Some("123456")).unwrap();
    }
    assert_eq!(alice.sign(key, Some("000000")).unwrap_err().why, Why::PinWrong);
    assert_eq!(alice.sign(key, Some("123456")).unwrap_err().why, Why::PinNeeded, "locked again");
}

#[test]
fn the_last_try_of_a_cards_pin_goes_only_to_somebody_who_was_told() {
    let world = World::new();
    world.card();
    world.sign_in_at_console(BOB);
    let (mut alice, mut bob) = (world.alice(), world.program(BOB, LoginKind::Console));
    assert_eq!(alice.unlock("12").unwrap_err().why, Why::PinWrong, "no card takes it: not sent");
    assert!(alice.unlock("000000").unwrap_err().words.contains("2 tries are left"));
    assert!(alice.unlock("000000").unwrap_err().words.contains("One try is left"));
    // It was Alice who was told. Bob is now, and his right PIN is not sent.
    let told = bob.unlock("123456").unwrap_err();
    assert_eq!(told.why, Why::PinWrong);
    assert!(told.words.starts_with("One PIN try is left"), "{}", told.words);
    bob.unlock("123456").unwrap();
    bob.done(&Request::Lock);
    for _ in 0..2 {
        alice.unlock("000000").unwrap_err();
    }
    assert_eq!(alice.unlock("000000").unwrap_err().why, Why::PinBlocked);
    assert_eq!(alice.unlock("123456").unwrap_err().why, Why::PinBlocked);
}

#[test]
fn a_card_that_is_taken_out_is_another_one_when_it_comes_back() {
    let world = World::new();
    let card = world.card();
    let mut alice = world.alice();
    let key = alice.card_keys()["9a"];
    alice.unlock("123456").unwrap();
    card.card_out(true);
    world.until_card_is(CardState::Empty);
    assert_eq!(alice.sign(key, None).unwrap_err().why, Why::Absent);
    assert_eq!(alice.unlock("123456").unwrap_err().why, Why::Absent);
    card.card_out(false);
    world.until_card_is(CardState::Locked);
    assert_eq!(alice.sign(key, None).unwrap_err().why, Why::PinNeeded);
    // So is one that was out while nobody looked.
    alice.unlock("123456").unwrap();
    card.card_out(true);
    card.card_out(false);
    assert_eq!(alice.sign(key, None).unwrap_err().why, Why::PinNeeded);
    world.unplug("card0");
    assert_eq!(alice.sign(key, None).unwrap_err().why, Why::Absent);
}

#[test]
fn of_two_cards_neither_is_given_the_pin() {
    let world = World::new();
    world.card();
    let mut alice = world.alice();
    alice.unlock("123456").unwrap();
    let other = Fake::new(Options { fido: false, card_pin: "111111", ..Options::default() });
    world.plug("card1", &other);
    alice.unlock("111111").unwrap();
    assert_eq!(alice.card_keys().len(), 3);
    alice.done(&Request::Lock);
    assert_eq!(alice.unlock("111111").unwrap_err().why, Why::Refused);
}

#[test]
fn keysd_takes_the_cards_power_as_it_ends() {
    let world = World::new();
    let card = world.card();
    let mut alice = world.alice();
    alice.unlock("123456").unwrap();
    let before = card.power_cuts();
    drop(world);
    assert_eq!(card.power_cuts(), before + 1);
}
