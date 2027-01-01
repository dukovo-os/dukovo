// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The PIV application (NIST SP 800-73-4): keys on P-256 in slots 9A, to
//! sign, and 9D, to agree on a secret, and if asked for in 9C, to sign with
//! the PIN before each signature, each with a certificate, behind a PIN of 3
//! tries. It also answers GET VERSION, which YubiKeys add and their
//! library asks first.

use p256::{PublicKey, SecretKey};
use zeroize::Zeroizing;

use crate::apdu::sw;
use crate::{crypto, der};

/// The application's identifier, with its version.
const AID: [u8; 11] = [0xa0, 0, 0, 3, 8, 0, 0, 0x10, 0, 1, 0];
const TRIES: u8 = 3;
const PIN_LENGTH: usize = 8;
const ALGORITHM_P256: u8 = 0x11;
const PIN_REFERENCE: u8 = 0x80;

const SELECT: u8 = 0xa4;
const GET_DATA: u8 = 0xcb;
const VERIFY: u8 = 0x20;
const CHANGE_REFERENCE_DATA: u8 = 0x24;
const GENERAL_AUTHENTICATE: u8 = 0x87;
const GET_VERSION: u8 = 0xfd;

/// A key's slot and certificate.
struct Slot {
    number: u8,
    /// The tag of the certificate's data object.
    object: [u8; 3],
    key: SecretKey,
    certificate: Vec<u8>,
}

pub struct Piv {
    /// The PIN, filled up with FF as it crosses.
    pin: Zeroizing<[u8; PIN_LENGTH]>,
    tries: u8,
    selected: bool,
    verified: bool,
    /// Whether the command before this one gave the right PIN, which the key
    /// of slot 9C wants each time.
    fresh: bool,
    slots: Vec<Slot>,
    /// The card holder's unique identifier.
    guid: [u8; 16],
}

fn slot(number: u8, object: [u8; 3], name: &str, usage: [u8; 2]) -> Slot {
    let key = crypto::new_key();
    let certificate = der::certificate(&key, name, usage);
    Slot { number, object, key, certificate }
}

/// One BER-TLV item of a single-byte tag, and what follows it.
fn item(bytes: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (&[tag, first], rest) = bytes.split_first_chunk()?;
    let (length, rest) = match first {
        0..=0x7f => (usize::from(first), rest),
        0x81 => (usize::from(*rest.first()?), &rest[1..]),
        0x82 => {
            let (length, rest) = rest.split_first_chunk()?;
            (usize::from(u16::from_be_bytes(*length)), rest)
        }
        _ => return None,
    };
    let (value, rest) = rest.split_at_checked(length)?;
    Some((tag, value, rest))
}

/// The value of `bytes` when they are one item with tag `tag`.
fn only(bytes: &[u8], tag: u8) -> Option<&[u8]> {
    match item(bytes)? {
        (found, value, []) if found == tag => Some(value),
        _ => None,
    }
}

/// A PIN as a new one may be: 6 to 8 bytes, then FF to the end.
fn is_pin(filled: &[u8]) -> bool {
    let length = filled.iter().position(|&byte| byte == 0xff).unwrap_or(filled.len());
    length >= 6 && filled[length..].iter().all(|&byte| byte == 0xff)
}

impl Piv {
    pub fn new(pin: &str) -> Piv {
        let mut filled = Zeroizing::new([0xff; PIN_LENGTH]);
        for (to, from) in filled.iter_mut().zip(pin.bytes()) {
            *to = from;
        }
        Piv {
            pin: filled,
            tries: TRIES,
            selected: false,
            verified: false,
            fresh: false,
            slots: vec![
                // digitalSignature, and keyAgreement.
                slot(0x9a, [0x5f, 0xc1, 0x05], "Virtual key authentication", [7, 0x80]),
                slot(0x9d, [0x5f, 0xc1, 0x0b], "Virtual key management", [3, 0x08]),
            ],
            guid: crypto::random(),
        }
    }

    /// Adds the key of digital signatures, of digitalSignature and
    /// nonRepudiation.
    pub fn add_signature_key(&mut self) {
        let name = "Virtual key signature";
        self.slots.push(slot(0x9c, [0x5f, 0xc1, 0x0a], name, [6, 0xc0]));
    }

    /// Power was lost or the card reset: nothing is selected or verified.
    pub fn reset(&mut self) {
        self.selected = false;
        self.verified = false;
        self.fresh = false;
    }

    /// The response data and status word of a command, its chain put
    /// together.
    pub fn command(&mut self, instruction: u8, p1: u8, p2: u8, data: &[u8]) -> (Vec<u8>, u16) {
        let fresh = std::mem::take(&mut self.fresh);
        let result = match instruction {
            SELECT => self.select(p1, p2, data),
            _ if !self.selected => Err(sw::NO_INSTRUCTION),
            GET_DATA => self.get_data(p1, p2, data),
            VERIFY => self.verify(p1, p2, data),
            CHANGE_REFERENCE_DATA => self.change_pin(p1, p2, data),
            GENERAL_AUTHENTICATE if p2 == 0x9c && !fresh => Err(sw::NOT_SATISFIED),
            GENERAL_AUTHENTICATE => self.authenticate(p1, p2, data),
            GET_VERSION if p1 == 0 && p2 == 0 => Ok(vec![5, 2, 7]),
            _ => Err(sw::NO_INSTRUCTION),
        };
        match result {
            Ok(response) => (response, sw::OK),
            Err(word) => (Vec::new(), word),
        }
    }

    /// SELECT by name, which may be the identifier's first bytes: 5 at least.
    fn select(&mut self, p1: u8, p2: u8, name: &[u8]) -> Result<Vec<u8>, u16> {
        if p1 != 0x04 || p2 != 0 {
            return Err(sw::WRONG_PARAMETERS);
        }
        if name.len() < 5 || !AID.starts_with(name) {
            return Err(sw::NOT_FOUND);
        }
        self.selected = true;
        // The application property template: its version, and who assigns
        // the identifiers.
        let version = der::tlv(&[0x4f], &AID[5..]);
        let authority = der::tlv(&[0x79], &der::tlv(&[0x4f], &AID[..5]));
        Ok(der::tlv(&[0x61], &[version, authority].concat()))
    }

    fn get_data(&self, p1: u8, p2: u8, data: &[u8]) -> Result<Vec<u8>, u16> {
        if p1 != 0x3f || p2 != 0xff {
            return Err(sw::WRONG_PARAMETERS);
        }
        let tag = only(data, 0x5c).ok_or(sw::WRONG_DATA)?;
        match tag {
            [0x7e] => Ok(discovery()),
            [0x5f, 0xc1, 0x02] => Ok(self.chuid()),
            _ => {
                let slot = self.slots.iter().find(|slot| slot.object == tag);
                let slot = slot.ok_or(sw::NOT_FOUND)?;
                // Uncompressed, and no error detection code.
                let object = [
                    der::tlv(&[0x70], &slot.certificate),
                    der::tlv(&[0x71], &[0]),
                    der::tlv(&[0xfe], &[]),
                ];
                Ok(der::tlv(&[0x53], &object.concat()))
            }
        }
    }

    /// The card holder unique identifier, unsigned: no issuer stands behind
    /// this card.
    fn chuid(&self) -> Vec<u8> {
        let object = [
            der::tlv(&[0x30], &[0; 25]),
            der::tlv(&[0x34], &self.guid),
            der::tlv(&[0x35], b"20491231"),
            der::tlv(&[0x3e], &[]),
            der::tlv(&[0xfe], &[]),
        ];
        der::tlv(&[0x53], &object.concat())
    }

    fn verify(&mut self, p1: u8, p2: u8, data: &[u8]) -> Result<Vec<u8>, u16> {
        if p2 != PIN_REFERENCE {
            return Err(sw::NO_REFERENCE);
        }
        match (p1, data.len()) {
            // Asks whether the PIN is verified, and how many tries are left.
            (0, 0) if self.verified => Ok(Vec::new()),
            (0, 0) if self.tries == 0 => Err(sw::BLOCKED),
            (0, 0) => Err(0x63c0 | u16::from(self.tries)),
            (0, PIN_LENGTH) => self.try_pin(data).map(|()| {
                self.verified = true;
                self.fresh = true;
                Vec::new()
            }),
            (0xff, 0) => {
                self.verified = false;
                Ok(Vec::new())
            }
            (0 | 0xff, _) => Err(sw::WRONG_DATA),
            _ => Err(sw::WRONG_PARAMETERS),
        }
    }

    /// Spends a try on `given`, and gives all tries back when it is right.
    fn try_pin(&mut self, given: &[u8]) -> Result<(), u16> {
        if self.tries == 0 {
            return Err(sw::BLOCKED);
        }
        if crypto::same(given, &*self.pin) {
            self.tries = TRIES;
            return Ok(());
        }
        self.tries -= 1;
        self.verified = false;
        Err(if self.tries == 0 { sw::BLOCKED } else { 0x63c0 | u16::from(self.tries) })
    }

    fn change_pin(&mut self, p1: u8, p2: u8, data: &[u8]) -> Result<Vec<u8>, u16> {
        if p1 != 0 {
            return Err(sw::WRONG_PARAMETERS);
        }
        if p2 != PIN_REFERENCE {
            return Err(sw::NO_REFERENCE);
        }
        let (old, new) = data.split_at_checked(PIN_LENGTH).ok_or(sw::WRONG_DATA)?;
        if new.len() != PIN_LENGTH || !is_pin(new) {
            return Err(sw::WRONG_DATA);
        }
        self.try_pin(old)?;
        self.pin.copy_from_slice(new);
        Ok(Vec::new())
    }

    /// GENERAL AUTHENTICATE with a slot's key: a template that asks for a
    /// response and gives a hash to sign or a point to agree with.
    fn authenticate(&mut self, p1: u8, p2: u8, data: &[u8]) -> Result<Vec<u8>, u16> {
        let slot = self.slots.iter().find(|slot| slot.number == p2);
        let slot = slot.ok_or(sw::WRONG_PARAMETERS)?;
        if p1 != ALGORITHM_P256 {
            return Err(sw::WRONG_PARAMETERS);
        }
        if !self.verified {
            return Err(sw::NOT_SATISFIED);
        }
        let mut template = only(data, 0x7c).ok_or(sw::WRONG_DATA)?;
        let mut asked = false;
        let mut given = None;
        while !template.is_empty() {
            let (tag, value, rest) = item(template).ok_or(sw::WRONG_DATA)?;
            match (tag, value) {
                (0x82, []) => asked = true,
                (0x81 | 0x85, value) if given.is_none() => given = Some((tag, value)),
                _ => return Err(sw::WRONG_DATA),
            }
            template = rest;
        }
        let output = match (given.filter(|_| asked), slot.number) {
            (Some((0x81, hash)), 0x9a | 0x9c) if (1..=32).contains(&hash.len()) => {
                // A shorter hash is the same number with zeroes before it.
                let mut number = [0; 32];
                number[32 - hash.len()..].copy_from_slice(hash);
                der::sign(&slot.key, &number)
            }
            (Some((0x85, point)), 0x9d) if point.len() == 65 => {
                let theirs = PublicKey::from_sec1_bytes(point).map_err(|_| sw::WRONG_DATA)?;
                crypto::agreed(&slot.key, &theirs).to_vec()
            }
            _ => return Err(sw::WRONG_DATA),
        };
        Ok(der::tlv(&[0x7c], &der::tlv(&[0x82], &output)))
    }
}

/// The discovery object: the application, and that its PIN alone verifies the
/// card holder.
fn discovery() -> Vec<u8> {
    let object = [der::tlv(&[0x4f], &AID), der::tlv(&[0x5f, 0x2f], &[0x40, 0x00])];
    der::tlv(&[0x7e], &object.concat())
}
