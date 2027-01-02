// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use p256::PublicKey;

use super::fido::signed;
use super::key;
use crate::apdu::sw;
use crate::crypto;
use crate::{Level, Options, VirtualKey};

const SELECT: &[u8] = &[0, 0xa4, 4, 0, 5, 0xa0, 0, 0, 3, 8];
const PIN: &[u8] = &[0, 0x20, 0, 0x80, 8, b'1', b'2', b'3', b'4', b'5', b'6', 0xff, 0xff];
const WRONG: &[u8] = &[0, 0x20, 0, 0x80, 8, b'0', b'0', b'0', b'0', b'0', b'0', 0xff, 0xff];
const CERTIFICATE: &[u8] = &[0, 0xcb, 0x3f, 0xff, 5, 0x5c, 3, 0x5f, 0xc1, 0x05];

fn message(kind: u8, sequence: u8, level: u16, data: &[u8]) -> Vec<u8> {
    let mut message = vec![kind];
    message.extend((data.len() as u32).to_le_bytes());
    message.extend([0, sequence, 0]);
    message.extend(level.to_le_bytes());
    message.extend(data);
    message
}

/// A transfer's answer: status, error, chain byte and data, after any asking
/// for time.
fn transfer(key: &mut VirtualKey, level: u16, data: &[u8]) -> (u8, u8, u8, Vec<u8>) {
    key.card_from_host(&message(0x6f, 9, level, data));
    loop {
        let answer = key.card_to_host().unwrap();
        assert_eq!((answer[0], answer[6]), (0x80, 9));
        if answer[7] != 0x80 {
            return (answer[7], answer[8], answer[9], answer[10..].to_vec());
        }
    }
}

fn powered(level: Level) -> (VirtualKey, Vec<u8>) {
    let mut key = key(Options { level, ..Options::default() });
    key.card_from_host(&message(0x62, 1, 0, &[]));
    let answer = key.card_to_host().unwrap();
    (key, answer[10..].to_vec())
}

/// An APDU to a reader of APDUs: the data and the status word.
fn apdu(key: &mut VirtualKey, command: &[u8]) -> (Vec<u8>, u16) {
    let (status, _, _, mut data) = transfer(key, 0, command);
    assert_eq!(status, 0);
    let word = data.split_off(data.len() - 2);
    (data, u16::from_be_bytes([word[0], word[1]]))
}

/// The key in the certificate of 9A: the point after the curve's name.
fn public_of(certificate: &[u8]) -> PublicKey {
    let curve = [0x3d, 0x03, 0x01, 0x07, 0x03, 0x42, 0x00];
    let at = certificate.windows(curve.len()).position(|w| w == curve).unwrap() + curve.len();
    PublicKey::from_sec1_bytes(&certificate[at..at + 65]).unwrap()
}

/// GENERAL AUTHENTICATE of `given`, with tag `tag`, by the key of `slot`.
fn authenticate(slot: u8, tag: u8, given: &[u8]) -> Vec<u8> {
    let length = given.len() as u8;
    let mut command = vec![0, 0x87, 0x11, slot, length + 6, 0x7c, length + 4, 0x82, 0, tag, length];
    command.extend(given);
    command.push(0);
    command
}

#[test]
fn the_reader_answers_only_a_powered_card_in_slot_0() {
    let mut key = key(Options::default());
    assert_eq!(transfer(&mut key, 0, SELECT).1, 0xfe);
    let mut other = message(0x65, 2, 0, &[]);
    other[5] = 1;
    key.card_from_host(&other);
    assert_eq!(key.card_to_host().unwrap()[7..9], [0x42, 5]);
    // A length that is not the message's, and a command the reader lacks.
    let mut short = message(0x6f, 3, 0, SELECT);
    short.pop();
    key.card_from_host(&short);
    assert_eq!(key.card_to_host().unwrap()[7..9], [0x41, 1]);
    key.card_from_host(&message(0x6b, 4, 0, &[]));
    assert_eq!(key.card_to_host().unwrap()[7..9], [0x41, 0]);
    let (mut key, atr) = powered(Level::ShortApdu);
    assert_eq!(atr.iter().skip(1).fold(0, |check, byte| check ^ byte), 0);
    let extended = [0, 0xcb, 0x3f, 0xff, 0, 0, 5, 0x5c, 3, 0x5f, 0xc1, 0x05];
    assert_eq!(transfer(&mut key, 0, &extended).1, 1);
}

#[test]
fn three_wrong_pins_block_the_card() {
    let (mut key, _) = powered(Level::ShortApdu);
    // Nothing is known before the application is selected.
    assert_eq!(apdu(&mut key, PIN).1, sw::NO_INSTRUCTION);
    assert_eq!(apdu(&mut key, SELECT).1, sw::OK);
    let query = [0, 0x20, 0, 0x80];
    assert_eq!(apdu(&mut key, &query).1, 0x63c3);
    assert_eq!(apdu(&mut key, WRONG).1, 0x63c2);
    // A PIN of the wrong length costs no try.
    assert_eq!(apdu(&mut key, &[0, 0x20, 0, 0x80, 1, 0x31]).1, sw::WRONG_DATA);
    assert_eq!(apdu(&mut key, PIN).1, sw::OK);
    assert_eq!(apdu(&mut key, &query).1, sw::OK);
    assert_eq!(apdu(&mut key, WRONG).1, 0x63c2);
    assert_eq!(apdu(&mut key, WRONG).1, 0x63c1);
    assert_eq!(apdu(&mut key, WRONG).1, sw::BLOCKED);
    assert_eq!(apdu(&mut key, PIN).1, sw::BLOCKED);
    key.replug();
    key.card_from_host(&message(0x62, 1, 0, &[]));
    assert_eq!(key.card_to_host().unwrap()[10], 0x3b);
    apdu(&mut key, SELECT);
    assert_eq!(apdu(&mut key, PIN).1, sw::BLOCKED);
}

#[test]
fn a_new_pin_needs_the_old_one_and_a_usable_form() {
    let (mut key, _) = powered(Level::ShortApdu);
    apdu(&mut key, SELECT);
    let change = |old: &[u8], new: &[u8]| [&[0, 0x24, 0, 0x80, 16][..], old, new].concat();
    let (old, new) = (b"123456\xff\xff", b"87654321");
    assert_eq!(apdu(&mut key, &change(old, b"12345\xff\xff\xff")).1, sw::WRONG_DATA);
    assert_eq!(apdu(&mut key, &change(new, new)).1, 0x63c2);
    assert_eq!(apdu(&mut key, &change(old, new)).1, sw::OK);
    assert_eq!(apdu(&mut key, PIN).1, 0x63c2);
}

#[test]
fn the_card_signs_and_agrees_for_whoever_gave_the_pin() {
    let (mut key, _) = powered(Level::ShortApdu);
    apdu(&mut key, SELECT);
    let hash = crypto::sha256(&[b"a message"]);
    assert_eq!(apdu(&mut key, &authenticate(0x9a, 0x81, &hash)).1, sw::NOT_SATISFIED);
    // The certificate is longer than a short response: the rest is fetched.
    let (mut object, word) = apdu(&mut key, CERTIFICATE);
    assert_eq!((object.len(), word >> 8), (256, 0x61));
    let (rest, word) = apdu(&mut key, &[0, 0xc0, 0, 0, 0]);
    assert_eq!(word, sw::OK);
    object.extend(rest);
    assert_eq!(apdu(&mut key, &[0, 0xc0, 0, 0, 0]).1, sw::NOT_NOW);
    let public = public_of(&object);
    apdu(&mut key, PIN);
    let (answer, word) = apdu(&mut key, &authenticate(0x9a, 0x81, &hash));
    assert_eq!((word, answer[0], answer[2]), (sw::OK, 0x7c, 0x82));
    assert!(signed(&public, b"a message", &answer[4..]));
    // 9D agrees and does not sign.
    assert_eq!(apdu(&mut key, &authenticate(0x9d, 0x81, &hash)).1, sw::WRONG_DATA);
    let ours = crypto::new_key();
    let (x, y) = crypto::coordinates(&ours.public_key());
    let point = [&[4][..], &x, &y].concat();
    let (answer, word) = apdu(&mut key, &authenticate(0x9d, 0x85, &point));
    assert_eq!((word, answer.len()), (sw::OK, 36));
    assert_eq!(apdu(&mut key, &authenticate(0x9d, 0x85, &[4; 65])).1, sw::WRONG_DATA);
    assert_eq!(apdu(&mut key, &authenticate(0x9c, 0x81, &hash)).1, sw::WRONG_PARAMETERS);
    // Power off forgets the PIN.
    key.card_from_host(&message(0x63, 2, 0, &[]));
    key.card_from_host(&message(0x62, 3, 0, &[]));
    key.card_to_host();
    key.card_to_host();
    apdu(&mut key, SELECT);
    assert_eq!(apdu(&mut key, &authenticate(0x9a, 0x81, &hash)).1, sw::NOT_SATISFIED);
}

#[test]
fn a_chain_of_commands_is_one_and_may_not_be_broken() {
    let (mut key, _) = powered(Level::ShortApdu);
    apdu(&mut key, SELECT);
    let first = [0x10, 0xcb, 0x3f, 0xff, 2, 0x5c, 1];
    assert_eq!(apdu(&mut key, &first).1, sw::OK);
    let (object, word) = apdu(&mut key, &[0, 0xcb, 0x3f, 0xff, 1, 0x7e]);
    assert_eq!((object[0], word), (0x7e, sw::OK));
    apdu(&mut key, &first);
    assert_eq!(apdu(&mut key, PIN).1, sw::CHAIN_BROKEN);
    assert_eq!(apdu(&mut key, &[0x80, 0xfd, 0, 0]).1, sw::NO_CLASS);
}

#[test]
fn an_extended_reader_carries_long_apdus_in_parts() {
    let (mut key, _) = powered(Level::ExtendedApdu);
    apdu(&mut key, SELECT);
    // The command in three parts.
    let command = [0, 0xcb, 0x3f, 0xff, 0, 0, 5, 0x5c, 3, 0x5f, 0xc1, 0x05, 0, 0];
    assert_eq!(transfer(&mut key, 1, &command[..4]).2, 0x10);
    assert_eq!(transfer(&mut key, 3, &command[4..8]).2, 0x10);
    let (_, _, chain, mut response) = transfer(&mut key, 2, &command[8..]);
    assert_eq!((chain, response.len()), (1, 261));
    let (_, _, chain, rest) = transfer(&mut key, 0x10, &[]);
    assert_eq!(chain, 2);
    response.extend(rest);
    assert_eq!(response[response.len() - 2..], [0x90, 0]);
    // A part that belongs to nothing.
    assert_eq!(transfer(&mut key, 2, &[0]).1, 8);
    assert_eq!(transfer(&mut key, 0x10, &[]).1, 8);
}

#[test]
fn t0_fetches_the_response_to_data_and_says_the_right_length() {
    let (mut key, atr) = powered(Level::TpduT0);
    assert_eq!(usize::from(atr[1]) + 2, atr.len());
    assert_eq!(apdu(&mut key, SELECT).1 >> 8, 0x61);
    // No Le after data, and no extended lengths.
    assert_eq!(apdu(&mut key, &[SELECT, &[0]].concat()).1, sw::WRONG_LENGTH);
    assert_eq!(apdu(&mut key, &[0, 0xfd, 0, 0, 0]).1, 0x6c03);
    assert_eq!(apdu(&mut key, &[0, 0xfd, 0, 0, 3]), (vec![5, 2, 7], sw::OK));
    let (data, word) = apdu(&mut key, CERTIFICATE);
    assert_eq!((data.len(), word), (0, 0x6100));
    let (start, word) = apdu(&mut key, &[0, 0xc0, 0, 0, 0]);
    assert_eq!((start.len(), word >> 8), (256, 0x61));
    let left = word as u8;
    assert_eq!(apdu(&mut key, &[0, 0xc0, 0, 0, left + 1]).1, 0x6c00 | u16::from(left));
    assert_eq!(apdu(&mut key, &[0, 0xc0, 0, 0, left]).1, sw::OK);
}

/// A T=1 block from the reader, and the card's.
fn block(key: &mut VirtualKey, control: u8, data: &[u8]) -> (u8, Vec<u8>) {
    let mut sent = [&[0, control, data.len() as u8][..], data].concat();
    sent.push(sent.iter().fold(0, |check, byte| check ^ byte));
    let (status, _, _, received) = transfer(key, 0, &sent);
    assert_eq!(status, 0);
    assert_eq!(received.iter().fold(0, |check, byte| check ^ byte), 0);
    assert_eq!(usize::from(received[2]) + 4, received.len());
    (received[1], received[3..received.len() - 1].to_vec())
}

#[test]
fn t1_chains_blocks_asks_for_time_and_refuses_bad_ones() {
    let (mut key, _) = powered(Level::TpduT1);
    assert_eq!(block(&mut key, 0xc1, &[254]), (0xe1, vec![254]));
    assert_eq!(block(&mut key, 0, SELECT).0, 0);
    // A wrong checksum, and a block out of turn: R-blocks that say so.
    let (_, _, _, refused) = transfer(&mut key, 0, &[0, 0x40, 0, 0x41]);
    assert_eq!(refused[1], 0x91);
    assert_eq!(block(&mut key, 0, SELECT).0, 0x92);
    // The PIN in two blocks, then a signature, which takes time.
    assert_eq!(block(&mut key, 0x60, &PIN[..6]).0, 0x80);
    assert_eq!(block(&mut key, 0x00, &PIN[6..]), (0x40, vec![0x90, 0]));
    assert_eq!(block(&mut key, 0xc1, &[32]), (0xe1, vec![32]));
    let sign = authenticate(0x9a, 0x81, &[1; 32]);
    assert_eq!(block(&mut key, 0x60, &sign[..32]).0, 0x80);
    let (control, time) = block(&mut key, 0x00, &sign[32..]);
    assert_eq!((control, time), (0xc3, vec![1]));
    let (control, first) = block(&mut key, 0xe3, &[1]);
    assert_eq!((control, first.len()), (0x20, 32));
    // Asked for again, it comes again; then the rest.
    assert_eq!(block(&mut key, 0x80, &[]), (0x20, first));
    let (control, second) = block(&mut key, 0x90, &[]);
    assert_eq!((control, second.len()), (0x60, 32));
    let (control, rest) = block(&mut key, 0x80, &[]);
    assert_eq!(control, 0x00);
    assert_eq!(rest[rest.len() - 2..], [0x90, 0]);
    assert_eq!(block(&mut key, 0xc0, &[]), (0xe0, Vec::new()));
}
