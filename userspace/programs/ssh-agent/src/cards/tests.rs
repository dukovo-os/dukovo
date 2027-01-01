// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::io::{BufRead as _, BufReader, Write as _};
use std::os::unix::net::UnixStream;

use keysd::protocol::{No, Why};
use p256::ecdsa::signature::hazmat::PrehashSigner as _;
use p256::ecdsa::{Signature as P256Signature, SigningKey};
use p256::pkcs8::EncodePublicKey as _;
use signature::Verifier as _;
use ssh_key::encoding::Decode as _;
use ssh_key::{PublicKey, Signature};

use super::*;
use crate::agent::Agent;
use crate::agent::tests::{Ring, now};

/// A keysd that answers as `answer` says, one line of a request with any
/// number of lines.
fn keysd(answer: impl Fn(Request) -> String + Send + 'static) -> Client {
    let (ours, theirs) = UnixStream::pair().unwrap();
    std::thread::spawn(move || {
        for line in BufReader::new(&theirs).lines() {
            let request = Request::parse(&line.unwrap()).unwrap();
            (&theirs).write_all(answer(request).as_bytes()).unwrap();
        }
    });
    Client::on(ours)
}

fn line(reader: &str, slot: &str, public: &[u8]) -> String {
    let (reader, slot) = (reader.to_owned(), slot.to_owned());
    let (algorithm, public) = (String::from("p256"), public.to_vec());
    Line::Key { reader, slot, algorithm, public, certificate: None }.line().to_string()
}

fn key_of(seed: u8) -> (SigningKey, Vec<u8>) {
    let key = SigningKey::from_slice(&[seed; 32]).unwrap();
    let public = key.verifying_key().to_public_key_der().unwrap().into_vec();
    (key, public)
}

#[test]
fn a_cards_key_is_listed_after_the_keyrings_and_signs_as_ssh_checks_it() {
    let (key, public) = key_of(7);
    let id: KeyId = Sha256::digest(&public).into();
    let mut client = keysd(move |request| match request {
        Request::CardKeys => {
            let other = key_of(8).1;
            // The key for signatures wants the PIN each time, and the one
            // for encryption signs nothing.
            let lines = [
                line("card0", "9c", &other),
                line("card0", "9d", &other),
                line("card0", "9e", &other),
                line("card1", "9a", &public),
                line("card1", "9e", b"no key"),
            ];
            format!("{}ok\n", lines.concat())
        }
        Request::Sign { key: asked, input, pin: None } if asked == id => {
            let signature: P256Signature = key.sign_prehash(&input).unwrap();
            Done::Signed(signature.to_der().as_bytes().to_vec()).line().to_string()
        }
        _ => No::new(Why::PinNeeded, "The card is locked.").line(),
    });
    let keys = keys(&mut client);
    let comments: Vec<_> = keys.iter().map(|key| key.comment.as_str()).collect();
    assert_eq!(comments, ["PIV slot 9a (card1)", "PIV slot 9e (card0)"]);

    let (mut agent, mut ring) = (Agent::default(), Ring { locked: false });
    let list = agent.answer(protocol::Request::List, &mut ring, &keys, now()).frame;
    assert_eq!(list[8], 3);
    let places: Vec<_> = ["work", "PIV slot 9a (card1)", "PIV slot 9e (card0)"]
        .map(|comment| list.windows(comment.len()).position(|part| part == comment.as_bytes()))
        .into();
    assert!(places[0].is_some() && places.is_sorted());

    // The agent has no such key itself, and says which is wanted.
    let wants = protocol::Request::Sign {
        key: keys[0].public.clone(),
        data: b"session".to_vec(),
        flags: 0,
    };
    let reply = agent.answer(wants, &mut ring, &[], now());
    assert_eq!(reply.frame[4], protocol::FAILURE);
    let wanted = reply.wanted.unwrap();
    assert_eq!(wanted.key, keys[0].public);
    let field = sign(&mut client, &keys[0], &wanted.data, wanted.flags).unwrap();
    let signature = Signature::decode(&mut &field[4..]).unwrap();
    let public = PublicKey::from_bytes(&keys[0].public).unwrap();
    public.key_data().verify(b"session", &signature).unwrap();
    assert!(sign(&mut client, &keys[1], b"session", 0).is_none(), "its card is locked");

    // `ssh-add -D` hides it like the keyring's.
    agent.answer(protocol::Request::RemoveAll, &mut ring, &keys, now());
    let list = agent.answer(protocol::Request::List, &mut ring, &keys, now()).frame;
    assert_eq!(list[8], 0);
    let wants = protocol::Request::Sign { key: wanted.key, data: Vec::new(), flags: 0 };
    assert!(agent.answer(wants, &mut ring, &[], now()).wanted.is_none());
}

#[test]
fn an_rsa_key_signs_with_the_hash_asked_for_and_never_with_sha_1() {
    // A modulus whose first bit is set, as SSH's numbers have a sign.
    let (modulus, exponent) = ([0xc1; 256], [1, 0, 1]);
    let tlv = |tag: u8, value: &[u8]| {
        let length = u16::try_from(value.len()).unwrap().to_be_bytes();
        [&[tag, 0x82][..], &length, value].concat()
    };
    let pair = [tlv(2, &[&[0], &modulus[..]].concat()), tlv(2, &exponent)].concat();
    let bits = [&[0], &tlv(0x30, &pair)[..]].concat();
    let rsa = [&[6, 9, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 1, 1][..], &[5, 0]].concat();
    let public = tlv(0x30, &[tlv(0x30, &rsa), tlv(3, &bits)].concat());
    let mut client = keysd(move |request| match request {
        Request::CardKeys => format!("{}ok\n", line("card0", "9a", &public)),
        // What comes back tells what was to be signed.
        Request::Sign { input, .. } => Done::Signed(input).line().to_string(),
        _ => unreachable!(),
    });
    let keys = keys(&mut client);
    let key = PublicKey::from_bytes(&keys[0].public).unwrap();
    let rsa = key.key_data().rsa().unwrap();
    assert_eq!(rsa.n().as_positive_bytes(), Some(&modulus[..]));
    assert_eq!(rsa.e().as_positive_bytes(), Some(&exponent[..]));
    assert!(sign(&mut client, &keys[0], b"session", 0).is_none());
    for (flags, name, hash, digest) in [
        (protocol::RSA_SHA2_256, "rsa-sha2-256", Hash::Sha256, Sha256::digest(b"session").to_vec()),
        (protocol::RSA_SHA2_512, "rsa-sha2-512", Hash::Sha512, Sha512::digest(b"session").to_vec()),
    ] {
        let field = sign(&mut client, &keys[0], b"session", flags).unwrap();
        let signature = Signature::decode(&mut &field[4..]).unwrap();
        assert_eq!(signature.algorithm().as_str(), name);
        let block = prepared(Algorithm::Rsa2048, hash, &digest).unwrap();
        assert_eq!(signature.as_bytes(), block);
    }
}

#[test]
fn a_keysd_that_does_not_answer_is_not_waited_for_longer_than_its_time() {
    let (ours, _silent) = UnixStream::pair().unwrap();
    let started = std::time::Instant::now();
    let mut client = Client::on(ours).within(std::time::Duration::from_millis(50));
    assert!(keys(&mut client).is_empty());
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
}
