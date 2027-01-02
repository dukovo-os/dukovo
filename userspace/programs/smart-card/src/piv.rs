// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The PIV application of a card (NIST SP 800-73-4, algorithms of SP
//! 800-78-4): which keys it holds, its PIN, and signing and decrypting with
//! them. The keys never leave the card. YubiKeys also say their version and
//! describe a key that has no certificate, by instructions of their own.
//!
//! A PIN of the wrong form is never sent, and neither is any PIN while one
//! try is left unless the caller says so: a card whose tries run out is
//! blocked.

use std::fmt;

use zeroize::Zeroizing;

use crate::Error;
use crate::apdu::{ANSWER_MAX, Apdu, Card};
use crate::spki;
use crate::tlv;

/// The application's identifier, without its version.
const APPLICATION: &[u8] = &[0xa0, 0x00, 0x00, 0x03, 0x08, 0x00, 0x00, 0x10, 0x00];

// Instructions. The last two are YubiKey's.
const SELECT: u8 = 0xa4;
const VERIFY: u8 = 0x20;
const CHANGE_REFERENCE_DATA: u8 = 0x24;
const GENERAL_AUTHENTICATE: u8 = 0x87;
const GET_DATA: u8 = 0xcb;
const GET_VERSION: u8 = 0xfd;
const GET_METADATA: u8 = 0xf7;

// The key references of the two PINs.
const APPLICATION_PIN: u8 = 0x80;
const GLOBAL_PIN: u8 = 0x00;

// Tags of GENERAL AUTHENTICATE's template.
const TEMPLATE: u8 = 0x7c;
const CHALLENGE: u8 = 0x81;
const ANSWER: u8 = 0x82;
const EXPONENTIATION: u8 = 0x85;

/// The most bytes of a message that an Ed25519 key signs: what one extended
/// command holds beside its frame.
const MESSAGE_MAX: usize = 65000;

/// The place of a key on a card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot(u8);

impl Slot {
    /// The key that says who the holder is.
    pub const AUTHENTICATION: Slot = Slot(0x9a);
    /// The key of digital signatures, which wants the PIN before each one.
    pub const SIGNATURE: Slot = Slot(0x9c);
    /// The key that others encrypt to.
    pub const KEY_MANAGEMENT: Slot = Slot(0x9d);
    /// The key that says which card it is, which needs no PIN.
    pub const CARD_AUTHENTICATION: Slot = Slot(0x9e);

    /// The slot of key reference `number`: 9A, 9C, 9D, 9E, or 82 to 95, the
    /// retired keys of management.
    #[must_use]
    pub fn new(number: u8) -> Option<Slot> {
        matches!(number, 0x82..=0x95 | 0x9a | 0x9c | 0x9d | 0x9e).then_some(Slot(number))
    }

    /// Its key reference.
    #[must_use]
    pub fn number(self) -> u8 {
        self.0
    }

    /// Every slot, the four main ones first.
    pub fn all() -> impl Iterator<Item = Slot> {
        [0x9a, 0x9c, 0x9d, 0x9e].into_iter().chain(0x82..=0x95).map(Slot)
    }

    /// The tag of the data object that holds the slot's certificate.
    fn object(self) -> [u8; 3] {
        let last = match self.0 {
            0x9a => 0x05,
            0x9c => 0x0a,
            0x9d => 0x0b,
            0x9e => 0x01,
            // The retired keys are 5FC10D on.
            retired => retired - 0x82 + 0x0d,
        };
        [0x5f, 0xc1, last]
    }
}

impl fmt::Display for Slot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:02x}", self.0)
    }
}

/// A kind of key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Algorithm {
    /// RSA with a modulus of 2048 bits.
    Rsa2048,
    /// RSA with a modulus of 3072 bits.
    Rsa3072,
    /// RSA with a modulus of 4096 bits.
    Rsa4096,
    /// ECDSA or ECDH on NIST P-256.
    P256,
    /// ECDSA or ECDH on NIST P-384.
    P384,
    /// EdDSA on edwards25519 (YubiKey 5.7 and later).
    Ed25519,
}

impl Algorithm {
    const ALL: [Algorithm; 6] = [
        Algorithm::Rsa2048,
        Algorithm::Rsa3072,
        Algorithm::Rsa4096,
        Algorithm::P256,
        Algorithm::P384,
        Algorithm::Ed25519,
    ];

    /// The card's identifier of it (P1 of GENERAL AUTHENTICATE).
    fn identifier(self) -> u8 {
        match self {
            Algorithm::Rsa2048 => 0x07,
            Algorithm::Rsa3072 => 0x05,
            Algorithm::Rsa4096 => 0x16,
            Algorithm::P256 => 0x11,
            Algorithm::P384 => 0x14,
            Algorithm::Ed25519 => 0xe0,
        }
    }

    /// The bytes of an RSA key's modulus.
    pub(crate) fn modulus(self) -> Option<usize> {
        match self {
            Algorithm::Rsa2048 => Some(256),
            Algorithm::Rsa3072 => Some(384),
            Algorithm::Rsa4096 => Some(512),
            _ => None,
        }
    }

    pub(crate) fn rsa(modulus: usize) -> Option<Algorithm> {
        Algorithm::ALL.into_iter().find(|algorithm| algorithm.modulus() == Some(modulus))
    }

    /// Its name in short, as keysd's protocol has it.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Algorithm::Rsa2048 => "rsa2048",
            Algorithm::Rsa3072 => "rsa3072",
            Algorithm::Rsa4096 => "rsa4096",
            Algorithm::P256 => "p256",
            Algorithm::P384 => "p384",
            Algorithm::Ed25519 => "ed25519",
        }
    }

    /// The bytes of one coordinate, and of a digest that is signed.
    fn field(self) -> Option<usize> {
        match self {
            Algorithm::P256 => Some(32),
            Algorithm::P384 => Some(48),
            _ => None,
        }
    }

    /// Whether `bytes` have the shape of an uncompressed point of this curve.
    pub(crate) fn is_point(self, bytes: &[u8]) -> bool {
        self.field().is_some_and(|field| bytes.len() == 1 + 2 * field && bytes[0] == 4)
    }
}

/// The hash functions whose digests a key signs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hash {
    /// SHA-256.
    Sha256,
    /// SHA-384.
    Sha384,
    /// SHA-512.
    Sha512,
}

impl Hash {
    /// The DER of a DigestInfo up to the digest (RFC 8017, 9.2, note 1), and
    /// the digest's length. The functions' identifiers differ in one byte.
    fn digest_info(self) -> ([u8; 19], usize) {
        let (last, length) = match self {
            Hash::Sha256 => (0x01, 32),
            Hash::Sha384 => (0x02, 48),
            Hash::Sha512 => (0x03, 64),
        };
        let identifier = [0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, last];
        let mut info =
            [0x30, 17 + length, 0x30, 0x0d, 0x06, 9, 0, 0, 0, 0, 0, 0, 0, 0, 0, 5, 0, 4, 0];
        info[6..15].copy_from_slice(&identifier);
        info[18] = length;
        (info, length.into())
    }
}

/// What a key of `algorithm` is given to sign `digest`, which `hash` made
/// of a message: the padded block of PKCS#1 v1.5 (RFC 8017, 9.2) for RSA,
/// and the digest itself for ECDSA.
///
/// # Errors
///
/// [`Error::Input`] for a digest that is not as long as the hash's, and for
/// Ed25519, which signs the message and no digest of it.
pub fn prepared(algorithm: Algorithm, hash: Hash, digest: &[u8]) -> Result<Vec<u8>, Error> {
    let (info, length) = hash.digest_info();
    if digest.len() != length {
        return Err(Error::Input("a digest of that length"));
    }
    let Some(modulus) = algorithm.modulus() else {
        return match algorithm {
            Algorithm::Ed25519 => Err(Error::Input("a digest with an Ed25519 key")),
            _ => Ok(digest.to_vec()),
        };
    };
    let mut block = vec![0xff; modulus];
    let end = modulus - info.len() - length;
    block[..2].copy_from_slice(&[0, 1]);
    block[end - 1] = 0;
    block[end..end + info.len()].copy_from_slice(&info);
    block[end + info.len()..].copy_from_slice(digest);
    Ok(block)
}

/// A key a card holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PivKey {
    /// Where it is.
    pub slot: Slot,
    /// What kind it is.
    pub algorithm: Algorithm,
    /// Its public half, a DER SubjectPublicKeyInfo.
    pub public: Vec<u8>,
    /// The DER certificate in its slot, if there is one.
    pub certificate: Option<Vec<u8>>,
}

/// How many wrong PINs a card still takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tries {
    /// So many; none when the PIN is blocked.
    Left(u8),
    /// The PIN was given since the card got power: the count is full, and the
    /// card does not say what it is.
    Verified,
}

/// The PIV application of a card, selected.
#[derive(Debug)]
pub struct Piv<C: Card> {
    card: C,
    // YubiKey's firmware version, if it is one.
    version: Option<[u8; 3]>,
    pin_reference: u8,
}

/// A PIN of `digits` only, or any printable characters, padded with FF to the
/// eight bytes of the card's.
fn pad(pin: &[u8], digits: bool) -> Result<Zeroizing<[u8; 8]>, Error> {
    let fits = |byte: &u8| if digits { byte.is_ascii_digit() } else { byte.is_ascii_graphic() };
    if !(6..=8).contains(&pin.len()) || !pin.iter().all(fits) {
        return Err(Error::PinShape);
    }
    let mut padded = Zeroizing::new([0xff; 8]);
    padded[..pin.len()].copy_from_slice(pin);
    Ok(padded)
}

/// What the status word of a command with a PIN says.
fn pin_status(sw: u16) -> Result<(), Error> {
    match sw {
        0x9000 => Ok(()),
        0x63c0 | 0x6983 => Err(Error::PinBlocked),
        // 63Cx: x tries are left.
        0x63c1..=0x63cf => Err(Error::PinWrong((sw & 0x0f) as u8)),
        0x6982 => Err(Error::PinNeeded),
        0x6a82 => Err(Error::NotFound),
        sw => Err(Error::Card(sw)),
    }
}

impl<C: Card> Piv<C> {
    /// Selects the application on `card`.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] for a card without it, and why the card did not
    /// answer.
    pub fn open(mut card: C) -> Result<Piv<C>, Error> {
        let select = Apdu::new(0, SELECT, 0x04, 0).data(APPLICATION).expect(256);
        card.transmit(&select)?.ok()?;
        let version = card.transmit(&Apdu::new(0, GET_VERSION, 0, 0).expect(256))?;
        let version =
            if version.sw == 0x9000 { version.data.first_chunk::<3>().copied() } else { None };
        let mut piv = Piv { card, version, pin_reference: APPLICATION_PIN };
        piv.pin_reference = piv.discover()?;
        Ok(piv)
    }

    /// YubiKey's firmware version, `None` for other cards.
    #[must_use]
    pub fn version(&self) -> Option<[u8; 3]> {
        self.version
    }

    /// The card under the application.
    pub fn card_mut(&mut self) -> &mut C {
        &mut self.card
    }

    /// The card itself, which is not put out for it.
    pub fn into_card(self) -> C {
        self.card
    }

    fn get(&mut self, object: &[u8]) -> Result<Option<Zeroizing<Vec<u8>>>, Error> {
        let list = tlv::object(0x5c, &[object]);
        let command = Apdu::new(0, GET_DATA, 0x3f, 0xff).data(&list).expect(ANSWER_MAX);
        match self.card.transmit(&command)?.ok() {
            Ok(data) => Ok(Some(data)),
            Err(Error::NotFound) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Which PIN the card's discovery object says to ask for first: the
    /// application's own unless the card has no such object.
    fn discover(&mut self) -> Result<u8, Error> {
        let object = match self.get(&[0x7e]) {
            Ok(object) => object,
            // It is optional, and some cards refuse what they lack.
            Err(Error::Card(_) | Error::PinNeeded) => None,
            Err(error) => return Err(error),
        };
        let policy = object
            .as_deref()
            .and_then(|object| tlv::find(object, 0x7e))
            .and_then(|object| tlv::find(object, 0x5f2f));
        Ok(match policy {
            // The global PIN satisfies the application and is preferred.
            Some([first, 0x20, ..]) if first & 0x20 != 0 => GLOBAL_PIN,
            _ => APPLICATION_PIN,
        })
    }

    /// The certificate in `slot`.
    ///
    /// # Errors
    ///
    /// [`Error::Compressed`], [`Error::Certificate`], and why the card did not
    /// give it.
    pub fn certificate(&mut self, slot: Slot) -> Result<Option<Vec<u8>>, Error> {
        let Some(data) = self.get(&slot.object())? else {
            return Ok(None);
        };
        let broken = Error::Certificate(slot);
        let Some(object) = tlv::find(&data, 0x53) else {
            return Err(broken);
        };
        // An empty object is an empty slot.
        if object.is_empty() {
            return Ok(None);
        }
        // CertInfo's low bit says that the certificate is compressed.
        if tlv::find(object, 0x71).and_then(<[u8]>::first).is_some_and(|info| info & 1 != 0) {
            return Err(Error::Compressed(slot));
        }
        match tlv::find(object, 0x70) {
            Some([]) => Ok(None),
            Some(certificate) => Ok(Some(certificate.to_vec())),
            None => Err(broken),
        }
    }

    /// The key that YubiKey's metadata describes, for a slot without a
    /// certificate.
    fn described(&mut self, slot: Slot) -> Result<Option<PivKey>, Error> {
        // Cards before version 5.3 and other cards do not know the command.
        let command = Apdu::new(0, GET_METADATA, 0, slot.number()).expect(ANSWER_MAX);
        let response = self.card.transmit(&command)?;
        if response.sw != 0x9000 {
            return Ok(None);
        }
        let algorithm = tlv::find(&response.data, 0x01).and_then(<[u8]>::first).and_then(|&id| {
            Algorithm::ALL.into_iter().find(|algorithm| algorithm.identifier() == id)
        });
        let Some(algorithm) = algorithm else {
            return Ok(None);
        };
        let public = tlv::find(&response.data, 0x04)
            .and_then(|key| spki::of_card_key(algorithm, key))
            .ok_or(Error::Certificate(slot))?;
        Ok(Some(PivKey { slot, algorithm, public, certificate: None }))
    }

    /// The key in `slot`, `None` for an empty one or one whose key this
    /// system does not use.
    ///
    /// # Errors
    ///
    /// [`Error::Compressed`], [`Error::Certificate`], and why the card did not
    /// say.
    pub fn key(&mut self, slot: Slot) -> Result<Option<PivKey>, Error> {
        let Some(certificate) = self.certificate(slot)? else {
            return match self.version {
                Some(_) => self.described(slot),
                None => Ok(None),
            };
        };
        let public = spki::of_certificate(&certificate).ok_or(Error::Certificate(slot))?;
        let public = public.to_vec();
        Ok(spki::algorithm(&public).map(|algorithm| PivKey {
            slot,
            algorithm,
            public,
            certificate: Some(certificate),
        }))
    }

    /// Every key of the card that can be used. A slot whose certificate
    /// cannot be read is passed over unless the card has no other key.
    ///
    /// # Errors
    ///
    /// Why the card did not say, or why its only certificates cannot be read.
    pub fn keys(&mut self) -> Result<Vec<PivKey>, Error> {
        let mut keys = Vec::new();
        let mut unread = None;
        for slot in Slot::all() {
            match self.key(slot) {
                Ok(key) => keys.extend(key),
                // What concerns this slot alone.
                Err(
                    error @ (Error::Compressed(_)
                    | Error::Certificate(_)
                    | Error::PinNeeded
                    | Error::Card(_)),
                ) => {
                    unread.get_or_insert(error);
                }
                Err(error) => return Err(error),
            }
        }
        match unread {
            Some(error) if keys.is_empty() => Err(error),
            _ => Ok(keys),
        }
    }

    /// How many wrong PINs the card still takes. Asking spends none.
    ///
    /// # Errors
    ///
    /// Why the card did not say.
    pub fn tries(&mut self) -> Result<Tries, Error> {
        let command = Apdu::new(0, VERIFY, 0, self.pin_reference);
        let sw = self.card.transmit(&command)?.sw;
        match pin_status(sw) {
            Ok(()) => Ok(Tries::Verified),
            Err(Error::PinWrong(left)) => Ok(Tries::Left(left)),
            Err(Error::PinBlocked) => Ok(Tries::Left(0)),
            Err(error) => Err(error),
        }
    }

    /// Sends the command that carries a PIN, unless the card's count says
    /// not to.
    fn with_pin(&mut self, instruction: u8, data: &[u8], last: bool) -> Result<(), Error> {
        match self.tries()? {
            Tries::Left(0) => return Err(Error::PinBlocked),
            Tries::Left(1) if !last => return Err(Error::LastTry),
            Tries::Left(_) | Tries::Verified => {}
        }
        let command = Apdu::new(0, instruction, 0, self.pin_reference).data(data);
        pin_status(self.card.transmit(&command)?.sw)
    }

    /// Gives the card its PIN. `last` says that the person means to spend the
    /// last try, having typed the PIN knowing that it is the last.
    ///
    /// # Errors
    ///
    /// [`Error::PinShape`], [`Error::PinWrong`], [`Error::PinBlocked`],
    /// [`Error::LastTry`], and why the card did not answer.
    pub fn verify(&mut self, pin: &[u8], last: bool) -> Result<(), Error> {
        let padded = pad(pin, false)?;
        self.with_pin(VERIFY, &padded[..], last)
    }

    /// Changes the PIN from `old` to `new`, 6 to 8 digits. `last` as in
    /// [`Piv::verify`].
    ///
    /// # Errors
    ///
    /// As [`Piv::verify`] for the old PIN.
    pub fn change_pin(&mut self, old: &[u8], new: &[u8], last: bool) -> Result<(), Error> {
        let mut both = Zeroizing::new([0; 16]);
        both[..8].copy_from_slice(&pad(old, false)?[..]);
        both[8..].copy_from_slice(&pad(new, true)?[..]);
        self.with_pin(CHANGE_REFERENCE_DATA, &both[..], last)
    }

    /// GENERAL AUTHENTICATE: gives the key `input` under `tag` and takes what
    /// it computes.
    fn authenticate(
        &mut self,
        slot: Slot,
        algorithm: Algorithm,
        tag: u8,
        input: &[u8],
    ) -> Result<Zeroizing<Vec<u8>>, Error> {
        let wanted =
            Zeroizing::new([tlv::object(ANSWER, &[]), tlv::object(tag, &[input])].concat());
        let template = Zeroizing::new(tlv::object(TEMPLATE, &[&wanted]));
        let command = Apdu::new(0, GENERAL_AUTHENTICATE, algorithm.identifier(), slot.number())
            .data(&template)
            .expect(256);
        let data = self.card.transmit(&command)?.ok()?;
        tlv::find(&data, TEMPLATE.into())
            .and_then(|template| tlv::find(template, ANSWER.into()))
            .map(|answer| Zeroizing::new(answer.to_vec()))
            .ok_or(Error::Protocol("a result that cannot be read"))
    }

    /// Signs with the key of `slot`. `input` is what its kind takes: the
    /// padded block for RSA, as long as the modulus; the digest for ECDSA,
    /// which gives a DER signature; the message for Ed25519.
    ///
    /// # Errors
    ///
    /// [`Error::Input`], [`Error::PinNeeded`], and why the card did not sign.
    pub fn sign(
        &mut self,
        slot: Slot,
        algorithm: Algorithm,
        input: &[u8],
    ) -> Result<Vec<u8>, Error> {
        let signature = if let Some(field) = algorithm.field() {
            if input.is_empty() || input.len() > 64 {
                return Err(Error::Input("a digest of that length"));
            }
            // A digest counts with its leftmost bytes, and a short one is a
            // small number.
            let mut digest = vec![0; field.saturating_sub(input.len())];
            digest.extend_from_slice(&input[..input.len().min(field)]);
            self.authenticate(slot, algorithm, CHALLENGE, &digest)?
        } else {
            let fits = match algorithm.modulus() {
                Some(modulus) => input.len() == modulus,
                None => input.len() <= MESSAGE_MAX,
            };
            if !fits {
                return Err(Error::Input("a block of the wrong length for the key"));
            }
            self.authenticate(slot, algorithm, CHALLENGE, input)?
        };
        let expected = algorithm.modulus().or((algorithm == Algorithm::Ed25519).then_some(64));
        if signature.is_empty() || expected.is_some_and(|length| signature.len() != length) {
            return Err(Error::Protocol("a signature of the wrong length"));
        }
        Ok(signature.to_vec())
    }

    /// Decrypts with the key of `slot`: for RSA, `data` is the encrypted
    /// block and the result still has its padding; for P-256 and P-384, `data`
    /// is the other side's uncompressed point and the result the shared
    /// secret (ECDH).
    ///
    /// # Errors
    ///
    /// [`Error::Input`], [`Error::PinNeeded`], and why the card did not.
    pub fn decrypt(
        &mut self,
        slot: Slot,
        algorithm: Algorithm,
        data: &[u8],
    ) -> Result<Zeroizing<Vec<u8>>, Error> {
        let (tag, length) = match (algorithm.modulus(), algorithm.field()) {
            (Some(modulus), _) if data.len() == modulus => (CHALLENGE, modulus),
            (_, Some(field)) if algorithm.is_point(data) => (EXPONENTIATION, field),
            _ => return Err(Error::Input("data the key cannot decrypt")),
        };
        let plain = self.authenticate(slot, algorithm, tag, data)?;
        if plain.len() != length {
            return Err(Error::Protocol("a result of the wrong length"));
        }
        Ok(plain)
    }
}

#[cfg(test)]
mod tests;
