// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A PIV card in a script, which takes the bytes of short commands.

mod certificates;

use std::collections::HashMap;

use certificates::*;

use super::*;
use crate::Response;

fn hex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&text[at..at + 2], 16).unwrap())
        .collect()
}

#[derive(Default)]
struct Script {
    objects: HashMap<Vec<u8>, Vec<u8>>,
    metadata: HashMap<u8, Vec<u8>>,
    yubikey: bool,
    tries: u8,
    // What GENERAL AUTHENTICATE answers.
    result: Vec<u8>,
    // The headers and data of the commands that arrived, chains put together.
    commands: Vec<([u8; 4], Vec<u8>)>,
    chain: Vec<u8>,
    rest: Vec<u8>,
}

impl Script {
    fn with_certificate(mut self, slot: Slot, certificate: &[u8], info: u8) -> Script {
        let object = [
            tlv::object(0x70, &[certificate]),
            tlv::object(0x71, &[&[info]]),
            tlv::object(0xfe, &[]),
        ]
        .concat();
        self.objects.insert(slot.object().to_vec(), tlv::object(0x53, &[&object]));
        self
    }

    /// `answer`, 256 bytes at a time.
    fn piece(&mut self, mut answer: Vec<u8>) -> Vec<u8> {
        if answer.len() > 256 {
            self.rest = answer.split_off(256);
            answer.extend_from_slice(&[0x61, u8::try_from(self.rest.len()).unwrap_or(0)]);
        } else {
            answer.extend_from_slice(&[0x90, 0]);
        }
        answer
    }

    fn command(&mut self, header: [u8; 4], data: &[u8]) -> Vec<u8> {
        self.commands.push((header, data.to_vec()));
        let status = |sw: u16| sw.to_be_bytes().to_vec();
        match header[1] {
            SELECT if data == APPLICATION => status(0x9000),
            GET_VERSION if self.yubikey => vec![5, 7, 1, 0x90, 0],
            GET_DATA => match self.objects.get(&data[2..]).cloned() {
                Some(object) => self.piece(object),
                None => status(0x6a82),
            },
            GET_METADATA if self.yubikey => match self.metadata.get(&header[3]).cloned() {
                Some(metadata) => self.piece(metadata),
                None => status(0x6a88),
            },
            VERIFY | CHANGE_REFERENCE_DATA => {
                if data.is_empty() {
                    status(0x63c0 | u16::from(self.tries))
                } else if data[..8] == *b"123456\xff\xff" {
                    status(0x9000)
                } else {
                    self.tries -= 1;
                    status(0x63c0 | u16::from(self.tries))
                }
            }
            GENERAL_AUTHENTICATE => {
                let answer = tlv::object(ANSWER, &[&self.result]);
                self.piece(tlv::object(TEMPLATE, &[&answer]))
            }
            0xc0 => {
                let rest = std::mem::take(&mut self.rest);
                self.piece(rest)
            }
            _ => status(0x6d00),
        }
    }

    fn raw(&mut self, bytes: &[u8]) -> Vec<u8> {
        let header = [bytes[0] & !0x10, bytes[1], bytes[2], bytes[3]];
        let data = match bytes.get(4) {
            Some(&length) if bytes.len() > 5 => &bytes[5..5 + usize::from(length)],
            _ => &[],
        };
        self.chain.extend_from_slice(data);
        if bytes[0] & 0x10 != 0 {
            return vec![0x90, 0];
        }
        let data = std::mem::take(&mut self.chain);
        self.command(header, &data)
    }
}

impl Card for Script {
    fn transmit(&mut self, apdu: &Apdu) -> Result<Response, Error> {
        crate::apdu::transmit(apdu, false, |bytes| Ok(Zeroizing::new(self.raw(bytes))))
    }
}

fn open(script: Script) -> Piv<Script> {
    Piv::open(script).expect("the application")
}

fn pins_sent(piv: &mut Piv<Script>) -> usize {
    let commands = &piv.card_mut().commands;
    commands.iter().filter(|(header, data)| header[1] == VERIFY && !data.is_empty()).count()
}

#[test]
fn the_keys_of_real_certificates_are_those_openssl_reads() {
    let script = Script::default()
        .with_certificate(Slot::AUTHENTICATION, &hex(P256_CERTIFICATE), 0)
        .with_certificate(Slot::SIGNATURE, &hex(RSA_CERTIFICATE), 0)
        .with_certificate(Slot::KEY_MANAGEMENT, &hex(P384_CERTIFICATE), 0)
        .with_certificate(Slot(0x95), &hex(ED25519_CERTIFICATE), 0);
    let keys = open(script).keys().unwrap();
    let found: Vec<_> = keys.iter().map(|k| (k.slot.number(), k.algorithm, &k.public)).collect();
    assert_eq!(
        found,
        [
            (0x9a, Algorithm::P256, &hex(P256_PUBLIC)),
            (0x9c, Algorithm::Rsa2048, &hex(RSA_PUBLIC)),
            (0x9d, Algorithm::P384, &hex(P384_PUBLIC)),
            (0x95, Algorithm::Ed25519, &hex(ED25519_PUBLIC)),
        ]
    );
    assert_eq!(keys[1].certificate, Some(hex(RSA_CERTIFICATE)));
}

#[test]
fn a_cut_or_changed_certificate_is_an_error_and_never_a_panic() {
    let certificate = hex(P256_CERTIFICATE);
    for length in 0..certificate.len() {
        let _ = spki::of_certificate(&certificate[..length]).and_then(spki::algorithm);
        let mut changed = certificate.clone();
        changed[length] ^= 0x81;
        let _ = spki::of_certificate(&changed).and_then(spki::algorithm);
    }
    let script = Script::default().with_certificate(Slot::AUTHENTICATION, &certificate[..40], 0);
    assert!(matches!(open(script).keys(), Err(Error::Certificate(Slot::AUTHENTICATION))));
}

#[test]
fn a_compressed_certificate_is_refused_by_name() {
    let script = Script::default().with_certificate(Slot::SIGNATURE, b"gzip", 1);
    let mut piv = open(script);
    let error = piv.key(Slot::SIGNATURE).unwrap_err();
    assert!(error.to_string().contains("slot 9c is compressed"));
    assert!(matches!(piv.keys(), Err(Error::Compressed(Slot::SIGNATURE))));
}

#[test]
fn a_key_without_a_certificate_is_described_by_a_yubikey() {
    for (algorithm, spki) in [
        (Algorithm::P256, P256_PUBLIC),
        (Algorithm::P384, P384_PUBLIC),
        (Algorithm::Rsa2048, RSA_PUBLIC),
        (Algorithm::Ed25519, ED25519_PUBLIC),
    ] {
        let spki = hex(spki);
        // The bare key out of openssl's encoding: what a card gives.
        let objects = match algorithm {
            Algorithm::Rsa2048 => {
                [tlv::object(0x81, &[&spki[33..289]]), tlv::object(0x82, &[&[1, 0, 1]])].concat()
            }
            Algorithm::P256 => tlv::object(0x86, &[&spki[spki.len() - 65..]]),
            Algorithm::P384 => tlv::object(0x86, &[&spki[spki.len() - 97..]]),
            Algorithm::Ed25519 => tlv::object(0x86, &[&spki[spki.len() - 32..]]),
            _ => unreachable!(),
        };
        let metadata =
            [tlv::object(1, &[&[algorithm.identifier()]]), tlv::object(4, &[&objects])].concat();
        let mut script = Script { yubikey: true, ..Script::default() };
        script.metadata.insert(0x9a, metadata);
        let mut piv = open(script);
        assert_eq!(piv.version(), Some([5, 7, 1]));
        let key = piv.key(Slot::AUTHENTICATION).unwrap().expect("a key");
        assert_eq!((key.algorithm, key.public, key.certificate), (algorithm, spki, None));
    }
}

#[test]
fn the_last_try_is_spent_only_when_the_caller_says_so() {
    let mut piv = open(Script { tries: 2, ..Script::default() });
    assert!(matches!(piv.verify(b"000000", false), Err(Error::PinWrong(1))));
    assert!(matches!(piv.verify(b"123456", false), Err(Error::LastTry)));
    assert!(matches!(piv.change_pin(b"123456", b"654321", false), Err(Error::LastTry)));
    assert_eq!(pins_sent(&mut piv), 1);
    piv.verify(b"123456", true).unwrap();
    assert!(matches!(piv.verify(b"000000", true), Err(Error::PinBlocked)));
    assert!(matches!(piv.verify(b"123456", true), Err(Error::PinBlocked)));
    assert_eq!(piv.tries().unwrap(), Tries::Left(0));
    assert_eq!(pins_sent(&mut piv), 3);
}

#[test]
fn a_pin_of_the_wrong_form_is_not_sent() {
    let mut piv = open(Script { tries: 3, ..Script::default() });
    for pin in [&b""[..], b"12345", b"123456789", b"1234567\xff", b"123 456"] {
        assert!(matches!(piv.verify(pin, true), Err(Error::PinShape)), "{pin:?}");
    }
    assert!(matches!(piv.change_pin(b"123456", b"abcdef", true), Err(Error::PinShape)));
    assert_eq!(pins_sent(&mut piv), 0);
    piv.change_pin(b"123456", b"7654321", false).unwrap();
    let (header, data) = piv.card_mut().commands.last().unwrap();
    assert_eq!(*header, [0, CHANGE_REFERENCE_DATA, 0, 0x80]);
    assert_eq!(data, b"123456\xff\xff7654321\xff");
}

#[test]
fn a_card_that_prefers_its_global_pin_is_given_it() {
    let mut script = Script { tries: 3, ..Script::default() };
    let discovery = tlv::object(0x7e, &[&[0x5f, 0x2f, 2, 0x60, 0x20]]);
    script.objects.insert(vec![0x7e], discovery);
    let mut piv = open(script);
    piv.verify(b"123456", false).unwrap();
    assert_eq!(piv.card_mut().commands.last().unwrap().0, [0, VERIFY, 0, 0]);
}

#[test]
fn signing_sends_what_the_key_takes() {
    let mut piv = open(Script { result: vec![0x30, 0], ..Script::default() });
    assert_eq!(piv.sign(Slot::AUTHENTICATION, Algorithm::P256, &[1; 48]).unwrap(), [0x30, 0]);
    let (header, data) = piv.card_mut().commands.last().unwrap().clone();
    assert_eq!(header, [0, 0x87, 0x11, 0x9a]);
    assert_eq!(data, [&[0x7c, 36, 0x82, 0, 0x81, 32][..], &[1; 32]].concat());
    // A digest shorter than the curve's is a small number.
    piv.sign(Slot::AUTHENTICATION, Algorithm::P384, &[1; 32]).unwrap();
    let data = &piv.card_mut().commands.last().unwrap().1;
    assert_eq!(data[data.len() - 48..], [[0; 16].as_slice(), &[1; 32]].concat());

    // An RSA block and its signature go in parts both ways.
    piv.card_mut().result = vec![3; 256];
    assert_eq!(piv.sign(Slot::SIGNATURE, Algorithm::Rsa2048, &[2; 256]).unwrap(), [3; 256]);
    assert_eq!(piv.card_mut().commands.iter().rev().nth(1).unwrap().1.len(), 266);
    assert!(matches!(
        piv.sign(Slot::SIGNATURE, Algorithm::Rsa2048, &[2; 255]),
        Err(Error::Input(_))
    ));
    assert!(matches!(
        piv.sign(Slot::SIGNATURE, Algorithm::Ed25519, b"message"),
        Err(Error::Protocol(_))
    ));
}

#[test]
fn decrypting_takes_a_block_or_a_point() {
    let mut piv = open(Script { result: vec![4; 32], ..Script::default() });
    let mut point = vec![4; 65];
    assert_eq!(*piv.decrypt(Slot::KEY_MANAGEMENT, Algorithm::P256, &point).unwrap(), [4; 32]);
    assert_eq!(piv.card_mut().commands.last().unwrap().1[4..6], [0x85, 65]);
    point[0] = 2;
    for (algorithm, data) in [
        (Algorithm::P256, &point[..]),
        (Algorithm::P384, &[4; 65]),
        (Algorithm::Rsa2048, &[0; 65]),
        (Algorithm::Ed25519, &[0; 32]),
    ] {
        let refused = piv.decrypt(Slot::KEY_MANAGEMENT, algorithm, data);
        assert!(matches!(refused, Err(Error::Input(_))), "{algorithm:?}");
    }
}

#[test]
fn slots_are_the_ones_that_hold_keys() {
    assert_eq!(Slot::all().count(), 24);
    assert!(Slot::all().all(|slot| Slot::new(slot.number()) == Some(slot)));
    assert!([0x00, 0x81, 0x96, 0x9b, 0x9f].into_iter().all(|n| Slot::new(n).is_none()));
    assert_eq!(Slot(0x95).object(), [0x5f, 0xc1, 0x20]);
}

#[test]
fn an_rsa_key_is_given_the_padded_digest_info_and_a_curve_the_digest() {
    // The prefixes as RFC 8017 prints them.
    for (hash, length, info) in [
        (Hash::Sha256, 32, "3031300d060960864801650304020105000420"),
        (Hash::Sha384, 48, "3041300d060960864801650304020205000430"),
        (Hash::Sha512, 64, "3051300d060960864801650304020305000440"),
    ] {
        let digest = vec![0xab; length];
        let block = prepared(Algorithm::Rsa3072, hash, &digest).unwrap();
        let byte = |at| u8::from_str_radix(&info[at..at + 2], 16).unwrap();
        let info: Vec<u8> = (0..info.len()).step_by(2).map(byte).collect();
        let padding = vec![0xff; 384 - 3 - 19 - length];
        assert_eq!(block, [&[0, 1], &padding[..], &[0], &info, &digest].concat());
        assert_eq!(prepared(Algorithm::P256, hash, &digest).unwrap(), digest);
        for (algorithm, digest) in
            [(Algorithm::Ed25519, &digest[..]), (Algorithm::Rsa2048, &digest[1..])]
        {
            assert!(matches!(prepared(algorithm, hash, digest), Err(Error::Input(_))));
        }
    }
}
